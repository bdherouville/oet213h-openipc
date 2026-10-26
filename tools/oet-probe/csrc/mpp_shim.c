/* MPP audio calls for oet-probe. Kept in C because these structs and ioctls come straight from the CV500 SDK
 * headers. The sequence follows br-ext-oet213h/imported/reference/package/oet-hwd/{audio_capture.c,video_audio.h},
 * which ran on the board. Mono 16-bit; the probe plays and records at 48 kHz, oetd's PCM stream at 8, 16 or 48 kHz. Returns 0 on success; failures print the MPI rc. */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>
#include "hi_common.h"
#include "hi_comm_aio.h"
#include "hi_comm_vb.h"
#include "mpi_audio.h"
#include "mpi_sys.h"
#include "mpi_vb.h"
#include "acodec.h"

#define FRAME 960 /* 20 ms at 48 kHz */

static int mpi(const char *name, HI_S32 rc)
{
    if (rc != HI_SUCCESS) printf("OET_PROBE_MPI %s rc=0x%08x\n", name, (unsigned)rc);
    return rc != HI_SUCCESS;
}

/* Set by the camera (cam.c) while it owns SYS and VB: audio then borrows its pools. */
int oet_sys_shared;

static int sys_open(void)
{
    VB_CONFIG_S pools = {0};
    if (oet_sys_shared) return 0;
    pools.u32MaxPoolCnt = 1;
    pools.astCommPool[0].u64BlkSize = 4096;
    pools.astCommPool[0].u32BlkCnt = 12;
    HI_MPI_SYS_Exit();
    HI_MPI_VB_Exit();
    return mpi("VB_SetConfig", HI_MPI_VB_SetConfig(&pools)) || mpi("VB_Init", HI_MPI_VB_Init()) ||
           mpi("SYS_Init", HI_MPI_SYS_Init());
}

static void sys_close(void)
{
    if (oet_sys_shared) return;
    HI_MPI_SYS_Exit();
    HI_MPI_VB_Exit();
}

static AIO_ATTR_S attr(unsigned rate)
{
    AIO_ATTR_S a = {0};
    a.enSamplerate = rate;
    a.enBitwidth = AUDIO_BIT_WIDTH_16;
    a.enWorkmode = AIO_MODE_I2S_MASTER;
    a.enSoundmode = AUDIO_SOUND_MODE_MONO;
    a.u32EXFlag = 1;
    a.u32FrmNum = 30;
    a.u32PtNumPerFrm = rate / 50;
    a.u32ChnCnt = 1;
    a.enI2sType = AIO_I2STYPE_INNERCODEC;
    return a;
}

/* One audio session at a time: the codec is reset when it opens, so AO and AI open together. */
static int codec = -1, ao, ai, sys; /* ao, ai: 1 = device enabled, 2 = channel too */
static unsigned frame, seq;

int oet_audio_close(void)
{
    int bad = 0;
    unsigned one = 1;
    if (ai > 1) bad |= mpi("AI_DisableChn", HI_MPI_AI_DisableChn(0, 0));
    if (ai) bad |= mpi("AI_Disable", HI_MPI_AI_Disable(0));
    if (ao > 1) bad |= mpi("AO_DisableChn", HI_MPI_AO_DisableChn(0, 0));
    if (ao) bad |= mpi("AO_Disable", HI_MPI_AO_Disable(0));
    if (codec >= 0) {
        ioctl(codec, ACODEC_SET_DACL_MUTE, &one);
        ioctl(codec, ACODEC_SET_DACR_MUTE, &one);
        close(codec);
    }
    if (sys) sys_close();
    codec = -1;
    ao = ai = sys = 0;
    return bad;
}

/* AI frame into pcm (frame samples); the number of samples, or -1. */
int oet_audio_read(short *pcm)
{
    AUDIO_FRAME_S f = {0};
    AEC_FRAME_S echo = {0};
    if (ai < 2 || mpi("AI_GetFrame", HI_MPI_AI_GetFrame(0, 0, &f, &echo, 1000))) return -1;
    unsigned n = f.u32Len / 2 < frame ? f.u32Len / 2 : frame;
    memcpy(pcm, (const void *)f.u64VirAddr[0], n * 2);
    return mpi("AI_ReleaseFrame", HI_MPI_AI_ReleaseFrame(0, 0, &f, &echo)) ? -1 : (int)n;
}

/* One AO frame of `frame` samples. 0 on success. */
int oet_audio_send(const short *pcm)
{
    AUDIO_FRAME_S f = {0};
    f.enBitwidth = AUDIO_BIT_WIDTH_16;
    f.enSoundmode = AUDIO_SOUND_MODE_MONO;
    f.u64VirAddr[0] = (HI_U8 *)pcm;
    f.u32Len = frame * 2;
    f.u32Seq = seq++;
    return ao < 2 || mpi("AO_SendFrame", HI_MPI_AO_SendFrame(0, 0, &f, 1000));
}

/* Lets the AO queue drain, at most 2 s. */
void oet_audio_drain(void)
{
    for (int i = 0; ao > 1 && i < 200; ++i) {
        AO_CHN_STATE_S s = {0};
        if (mpi("AO_QueryChnStat", HI_MPI_AO_QueryChnStat(0, 0, &s)) || !s.u32ChnBusyNum) break;
        usleep(10000);
    }
}

/* rate 8000, 16000 or 48000 Hz; `out` opens AO, `in` opens AI. Frames are 20 ms: rate / 50 samples.
 * Returns the frame size, or 0 on failure. */
unsigned oet_audio_open(unsigned rate, int out, int in, int volume_db, unsigned input_db)
{
    unsigned fs = rate == 8000 ? ACODEC_FS_8000 : rate == 16000 ? ACODEC_FS_16000 : rate == 48000 ? ACODEC_FS_48000 : 0;
    unsigned zero = 0, mixer = ACODEC_MIXER_IN1, gain = 7;
    AIO_ATTR_S a = attr(rate);
    AI_CHN_PARAM_S param = {.u32UsrFrmDepth = 8};
    short settle[960];
    if (!fs || codec >= 0 || !(out || in)) return 0;
    if (sys_open()) goto fail;
    sys = 1;
    codec = open("/dev/acodec", O_RDWR | O_CLOEXEC);
    if (codec < 0 || ioctl(codec, ACODEC_SOFT_RESET_CTRL) || (in && ioctl(codec, ACODEC_SET_MIXER_MIC, &mixer)) ||
        ioctl(codec, ACODEC_SET_I2S1_FS, &fs) ||
        (out && (ioctl(codec, ACODEC_SET_PD_DACL, &zero) || ioctl(codec, ACODEC_SET_PD_DACR, &zero) ||
                 ioctl(codec, ACODEC_SET_DACL_MUTE, &zero) || ioctl(codec, ACODEC_SET_DACR_MUTE, &zero))) ||
        (in && (ioctl(codec, ACODEC_SET_GAIN_MICR, &gain) || ioctl(codec, ACODEC_SET_GAIN_MICL, &gain) ||
                ioctl(codec, ACODEC_SET_INPUT_VOL, &input_db)))) {
        perror("acodec");
        goto fail;
    }
    frame = rate / 50;
    seq = 0;
    if (out) {
        if (mpi("AO_SetPubAttr", HI_MPI_AO_SetPubAttr(0, &a)) || mpi("AO_Enable", HI_MPI_AO_Enable(0))) goto fail;
        ao = 1;
        if (mpi("AO_EnableChn", HI_MPI_AO_EnableChn(0, 0))) goto fail;
        ao = 2;
        if (mpi("AO_SetVolume", HI_MPI_AO_SetVolume(0, volume_db))) goto fail;
    }
    if (in) {
        if (mpi("AI_SetPubAttr", HI_MPI_AI_SetPubAttr(0, &a)) || mpi("AI_Enable", HI_MPI_AI_Enable(0))) goto fail;
        ai = 1;
        if (mpi("AI_EnableChn", HI_MPI_AI_EnableChn(0, 0))) goto fail;
        ai = 2;
        if (mpi("AI_SetChnParam", HI_MPI_AI_SetChnParam(0, 0, &param))) goto fail;
        /* The ADC start-up transient reaches the rail; the reference drains 300 ms (15 frames) first. */
        for (int i = 0; i < 15; ++i)
            if (oet_audio_read(settle) < 0) goto fail;
    }
    return frame;
fail:
    oet_audio_close();
    return 0;
}

int oet_ao_play(const short *pcm, unsigned samples, int volume_db)
{
    int bad = !oet_audio_open(48000, 1, 0, volume_db, 0);
    for (unsigned off = 0; !bad && off + FRAME <= samples; off += FRAME) bad = oet_audio_send(pcm + off);
    if (!bad) oet_audio_drain();
    return oet_audio_close() | bad;
}

int oet_ai_record(short *pcm, unsigned samples, unsigned input_db)
{
    short f[FRAME];
    int bad = !oet_audio_open(48000, 0, 1, 0, input_db);
    for (unsigned got = 0; !bad && got < samples;) {
        int n = oet_audio_read(f);
        if (n < 0) {
            bad = 1;
            break;
        }
        if ((unsigned)n > samples - got) n = samples - got;
        memcpy(pcm + got, f, n * 2);
        got += n;
    }
    return oet_audio_close() | bad;
}
