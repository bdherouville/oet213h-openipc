/* MPP audio calls for oet-probe. Kept in C because these structs and ioctls come straight from the CV500 SDK
 * headers. The sequence follows br-ext-oet213h/imported/reference/package/oet-hwd/{audio_capture.c,video_audio.h},
 * which ran on the board. 48 kHz mono 16-bit throughout. Returns 0 on success; failures print the MPI rc. */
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

static AIO_ATTR_S attr(void)
{
    AIO_ATTR_S a = {0};
    a.enSamplerate = AUDIO_SAMPLE_RATE_48000;
    a.enBitwidth = AUDIO_BIT_WIDTH_16;
    a.enWorkmode = AIO_MODE_I2S_MASTER;
    a.enSoundmode = AUDIO_SOUND_MODE_MONO;
    a.u32EXFlag = 1;
    a.u32FrmNum = 30;
    a.u32PtNumPerFrm = FRAME;
    a.u32ChnCnt = 1;
    a.enI2sType = AIO_I2STYPE_INNERCODEC;
    return a;
}

int oet_ao_play(const short *pcm, unsigned samples, int volume_db)
{
    int bad = 1, codec = -1, dev = 0, chn = 0;
    unsigned rate = ACODEC_FS_48000, zero = 0, one = 1;
    AIO_ATTR_S a = attr();
    if (sys_open()) goto out;
    codec = open("/dev/acodec", O_RDWR | O_CLOEXEC);
    if (codec < 0 || ioctl(codec, ACODEC_SOFT_RESET_CTRL) || ioctl(codec, ACODEC_SET_I2S1_FS, &rate) ||
        ioctl(codec, ACODEC_SET_PD_DACL, &zero) || ioctl(codec, ACODEC_SET_PD_DACR, &zero) ||
        ioctl(codec, ACODEC_SET_DACL_MUTE, &zero) || ioctl(codec, ACODEC_SET_DACR_MUTE, &zero)) {
        perror("acodec");
        goto out;
    }
    if (mpi("AO_SetPubAttr", HI_MPI_AO_SetPubAttr(0, &a)) || mpi("AO_Enable", HI_MPI_AO_Enable(0))) goto out;
    dev = 1;
    if (mpi("AO_EnableChn", HI_MPI_AO_EnableChn(0, 0))) goto out;
    chn = 1;
    if (mpi("AO_SetVolume", HI_MPI_AO_SetVolume(0, volume_db))) goto out;
    for (unsigned off = 0; off + FRAME <= samples; off += FRAME) {
        AUDIO_FRAME_S f = {0};
        f.enBitwidth = AUDIO_BIT_WIDTH_16;
        f.enSoundmode = AUDIO_SOUND_MODE_MONO;
        f.u64VirAddr[0] = (HI_U8 *)(pcm + off);
        f.u32Len = FRAME * 2;
        f.u32Seq = off / FRAME;
        if (mpi("AO_SendFrame", HI_MPI_AO_SendFrame(0, 0, &f, 1000))) goto out;
    }
    for (int i = 0; i < 200; ++i) { /* let the queue drain, at most 2 s */
        AO_CHN_STATE_S s = {0};
        if (mpi("AO_QueryChnStat", HI_MPI_AO_QueryChnStat(0, 0, &s)) || !s.u32ChnBusyNum) break;
        usleep(10000);
    }
    bad = 0;
out:
    if (chn) bad |= mpi("AO_DisableChn", HI_MPI_AO_DisableChn(0, 0));
    if (dev) bad |= mpi("AO_Disable", HI_MPI_AO_Disable(0));
    if (codec >= 0) {
        ioctl(codec, ACODEC_SET_DACL_MUTE, &one);
        ioctl(codec, ACODEC_SET_DACR_MUTE, &one);
        close(codec);
    }
    sys_close();
    return bad;
}

int oet_ai_record(short *pcm, unsigned samples, unsigned input_db)
{
    int bad = 1, codec = -1, dev = 0, chn = 0;
    unsigned mixer = ACODEC_MIXER_IN1, rate = ACODEC_FS_48000, gain = 7, settle = 0, got = 0;
    AIO_ATTR_S a = attr();
    AI_CHN_PARAM_S param = {.u32UsrFrmDepth = 8};
    if (sys_open()) goto out;
    codec = open("/dev/acodec", O_RDWR | O_CLOEXEC);
    if (codec < 0 || ioctl(codec, ACODEC_SOFT_RESET_CTRL) || ioctl(codec, ACODEC_SET_MIXER_MIC, &mixer) ||
        ioctl(codec, ACODEC_SET_I2S1_FS, &rate) || ioctl(codec, ACODEC_SET_GAIN_MICR, &gain) ||
        ioctl(codec, ACODEC_SET_GAIN_MICL, &gain) || ioctl(codec, ACODEC_SET_INPUT_VOL, &input_db)) {
        perror("acodec");
        goto out;
    }
    if (mpi("AI_SetPubAttr", HI_MPI_AI_SetPubAttr(0, &a)) || mpi("AI_Enable", HI_MPI_AI_Enable(0))) goto out;
    dev = 1;
    if (mpi("AI_EnableChn", HI_MPI_AI_EnableChn(0, 0))) goto out;
    chn = 1;
    if (mpi("AI_SetChnParam", HI_MPI_AI_SetChnParam(0, 0, &param))) goto out;
    while (got < samples) {
        AUDIO_FRAME_S f = {0};
        AEC_FRAME_S echo = {0};
        if (mpi("AI_GetFrame", HI_MPI_AI_GetFrame(0, 0, &f, &echo, 1000))) goto out;
        unsigned n = f.u32Len / 2;
        /* The ADC start-up transient reaches the rail; the reference drains 300 ms (15 frames) first. */
        if (settle++ >= 15) {
            if (n > samples - got) n = samples - got;
            memcpy(pcm + got, (const void *)f.u64VirAddr[0], n * 2);
            got += n;
        }
        if (mpi("AI_ReleaseFrame", HI_MPI_AI_ReleaseFrame(0, 0, &f, &echo))) goto out;
    }
    bad = 0;
out:
    if (chn) bad |= mpi("AI_DisableChn", HI_MPI_AI_DisableChn(0, 0));
    if (dev) bad |= mpi("AI_Disable", HI_MPI_AI_Disable(0));
    if (codec >= 0) close(codec);
    sys_close();
    return bad;
}
