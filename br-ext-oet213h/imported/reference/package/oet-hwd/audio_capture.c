#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <limits.h>
#include <math.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>
#include "mpi_audio.h"
#include "mpi_sys.h"
#include "mpi_vb.h"
#include "acodec.h"

static volatile sig_atomic_t stopped;
static void stop(int signal_number) { (void)signal_number; stopped=1; }
static double seconds(void) {
    struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t);
    return t.tv_sec+t.tv_nsec/1e9;
}
static int mpi(const char *name, int rc) {
    printf("OET_AUDIO_MPI %s rc=0x%08x\n",name,(unsigned)rc);fflush(stdout);
    return rc!=0;
}
static void le32(unsigned char *p,uint32_t v) {
    for (unsigned i=0;i<4;i++) p[i]=(unsigned char)(v>>(8*i));
}
static int wav_header(FILE *f,uint32_t bytes,unsigned hz) {
    unsigned char h[44]={0};
    memcpy(h,"RIFF",4);le32(h+4,bytes+36);memcpy(h+8,"WAVEfmt ",8);
    le32(h+16,16);h[20]=1;h[22]=1;le32(h+24,hz);le32(h+28,hz*2);
    h[32]=2;h[34]=16;memcpy(h+36,"data",4);le32(h+40,bytes);
    return fseek(f,0,SEEK_SET) || fwrite(h,1,sizeof(h),f)!=sizeof(h);
}
static int number(const char *s,long *out) {
    char *end;errno=0;*out=strtol(s,&end,10);
    return errno || !*s || *end;
}
int main(int argc,char **argv) {
    long sample_rate=8000;
    if (argc==4 && !strcmp(argv[1],"--self-test")) {
        if (number(argv[3],&sample_rate) || (sample_rate!=8000 && sample_rate!=48000)) return 2;
        FILE *f=fopen(argv[2],"wx");if (!f) return 1;
        unsigned char pcm[320]={0};pcm[0]=0x34;pcm[1]=0x12;
        int bad=wav_header(f,sizeof(pcm),(unsigned)sample_rate) || fwrite(pcm,1,sizeof(pcm),f)!=sizeof(pcm);
        return fclose(f)!=0 || bad;
    }
    long duration,volume;
    const int shared_sys=argc==6 && !strcmp(argv[5],"--shared-sys");
    if ((argc!=4 && argc!=5 && !shared_sys) || (argc>=5 && number(argv[4],&sample_rate)) ||
        (sample_rate!=8000 && sample_rate!=48000) ||
        number(argv[2],&duration) || (duration!=5 && duration!=10 && duration!=15) ||
        number(argv[3],&volume) || volume<0 || volume>40 || argv[1][0]!='/') {
        fputs("usage: oet-audio /absolute/new.wav 5|10|15 input_db(0..40) [8000|48000 [--shared-sys]]\n",stderr);return 2;
    }
    char part[PATH_MAX];
    if (snprintf(part,sizeof(part),"%s.part",argv[1])>=(int)sizeof(part)) return 2;
    FILE *file=fopen(part,"wx");if (!file) {perror("audio output");return 1;}
    unsigned hz=(unsigned)sample_rate,frame_samples=hz/50;
    int bad=wav_header(file,0,hz),codec=-1,vb=0,sys=0,ai=0,channel=0;
    unsigned bytes=0,frames=0,peak=0,settling_frames=0;uint64_t energy=0,first_pts=0,last_pts=0;
    unsigned last_seq=0;
    signal(SIGINT,stop);signal(SIGTERM,stop);
    if (bad) goto done;
    if (!shared_sys) {
        VB_CONFIG_S pools={0};pools.u32MaxPoolCnt=1;
        pools.astCommPool[0].u64BlkSize=4096;pools.astCommPool[0].u32BlkCnt=8;
        if (mpi("VB_SetConfig",HI_MPI_VB_SetConfig(&pools))) {bad=1;goto done;}
        if (mpi("VB_Init",HI_MPI_VB_Init())) {bad=1;goto done;}vb=1;
        if (mpi("SYS_Init",HI_MPI_SYS_Init())) {bad=1;goto done;}sys=1;
    } else {
        /* Camera owner must keep SYS/VB and a 4096-byte x8 pool alive until exit. */
        /* Attach this process's MPI mappings; only the camera calls SYS/VB Exit. */
        if (mpi("SYS_Init_shared_process",HI_MPI_SYS_Init())) {bad=1;goto done;}
        puts("OET_AUDIO_SHARED_SYS owner=camera no_vb_config_or_global_exit");
    }
    codec=open("/dev/acodec",O_RDWR|O_CLOEXEC);
    if (codec<0) {perror("acodec");bad=1;goto done;}
    unsigned mixer=ACODEC_MIXER_IN1,rate=hz==48000?ACODEC_FS_48000:ACODEC_FS_8000,gain=7,vol=(unsigned)volume;
    if (ioctl(codec,ACODEC_SOFT_RESET_CTRL) || ioctl(codec,ACODEC_SET_MIXER_MIC,&mixer) ||
        ioctl(codec,ACODEC_SET_I2S1_FS,&rate) || ioctl(codec,ACODEC_SET_GAIN_MICR,&gain) ||
        ioctl(codec,ACODEC_SET_GAIN_MICL,&gain) || ioctl(codec,ACODEC_SET_INPUT_VOL,&vol) ||
        ioctl(codec,ACODEC_GET_INPUT_VOL,&vol)) {perror("codec configuration");bad=1;goto done;}
    printf("OET_AUDIO_CODEC input_db=%u rate=%u mixer=1\n",vol,hz);
    AIO_ATTR_S attr={0};attr.enSamplerate=(AUDIO_SAMPLE_RATE_E)hz;
    attr.enBitwidth=AUDIO_BIT_WIDTH_16;attr.enWorkmode=AIO_MODE_I2S_MASTER;
    attr.enSoundmode=AUDIO_SOUND_MODE_MONO;attr.u32EXFlag=1;attr.u32FrmNum=30;
    attr.u32PtNumPerFrm=frame_samples;attr.u32ChnCnt=1;attr.enI2sType=AIO_I2STYPE_INNERCODEC;
    if (mpi("AI_SetPubAttr",HI_MPI_AI_SetPubAttr(0,&attr))) {bad=1;goto done;}
    if (mpi("AI_Enable",HI_MPI_AI_Enable(0))) {bad=1;goto done;}ai=1;
    if (mpi("AI_EnableChn",HI_MPI_AI_EnableChn(0,0))) {bad=1;goto done;}channel=1;
    AI_CHN_PARAM_S param={.u32UsrFrmDepth=8};
    if (mpi("AI_SetChnParam",HI_MPI_AI_SetChnParam(0,0,&param))) {bad=1;goto done;}
    double start=seconds();unsigned target=(unsigned)duration*hz*2;
    while (!stopped && bytes<target && seconds()-start<duration+5) {
        AUDIO_FRAME_S frame={0};AEC_FRAME_S echo={0};
        if (mpi("AI_GetFrame",HI_MPI_AI_GetFrame(0,0,&frame,&echo,1000))) {bad=1;break;}
        int invalid=frame.enBitwidth!=AUDIO_BIT_WIDTH_16 || frame.enSoundmode!=AUDIO_SOUND_MODE_MONO ||
            !frame.u64VirAddr[0] || frame.u32Len!=frame_samples*2 ||
            (frames && (frame.u64TimeStamp<=last_pts || frame.u32Seq!=last_seq+1));
        /* S97: ADC startup reached the rail in samples20..32. Drain 300ms before recording. */
        if (!invalid && settling_frames<15) {
            settling_frames++;
            bad=mpi("AI_ReleaseFrame_settling",HI_MPI_AI_ReleaseFrame(0,0,&frame,&echo));
            if (bad) break;
            if (settling_frames==15) printf("OET_AUDIO_SETTLED discarded_frames=15 samples=%u\n",15*frame_samples);
            continue;
        }
        if (!invalid) {
            if (!frames) first_pts=frame.u64TimeStamp;
            last_pts=frame.u64TimeStamp;last_seq=frame.u32Seq;
            const unsigned char *p=frame.u64VirAddr[0];
            for (unsigned i=0;i<frame.u32Len;i+=2) {
                int sample=(int16_t)(p[i]|((unsigned)p[i+1]<<8));
                unsigned amplitude=(unsigned)(sample<0?-sample:sample);
                if (amplitude>peak) peak=amplitude;
                energy+=(int64_t)sample*sample;
            }
            bad=fwrite(p,1,frame.u32Len,file)!=frame.u32Len;
            bytes+=frame.u32Len;frames++;
            printf("OET_AUDIO_FRAME seq=%u pts=%" PRIu64 " bytes=%u\n",frame.u32Seq,(uint64_t)frame.u64TimeStamp,frame.u32Len);
        }
        bad|=mpi("AI_ReleaseFrame",HI_MPI_AI_ReleaseFrame(0,0,&frame,&echo));
        if (invalid || bad) {bad=1;break;}
    }
    if (stopped || bytes!=target) bad=1;
    printf("OET_AUDIO_CAPTURE frames=%u bytes=%u first_pts=%" PRIu64 " last_pts=%" PRIu64 " wall_s=%.3f peak=%u rms=%.3f\n",
           frames,bytes,first_pts,last_pts,seconds()-start,peak,bytes?sqrt((double)energy/(bytes/2)):0);
done:
    if (channel) bad|=mpi("AI_DisableChn",HI_MPI_AI_DisableChn(0,0));
    if (ai) bad|=mpi("AI_Disable",HI_MPI_AI_Disable(0));
    if (codec>=0 && close(codec)) bad=1;
    if (sys) bad|=mpi("SYS_Exit",HI_MPI_SYS_Exit());
    if (vb) bad|=mpi("VB_Exit",HI_MPI_VB_Exit());
    if (!bad) bad=wav_header(file,bytes,hz) || fflush(file) || fsync(fileno(file));
    if (fclose(file)) bad=1;
    if (!bad && link(part,argv[1])) {perror("publish WAV");bad=1;}
    if (unlink(part)) bad=1;
    puts(bad?"OET_AUDIO_FAILED":"OET_AUDIO_WAV_COMPLETE");return bad?1:0;
}
