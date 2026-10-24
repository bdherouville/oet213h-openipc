#include <pthread.h>
#include <stdatomic.h>
#include "mpi_audio.h"
#include "mpi_vb.h"
#include "acodec.h"
#include "speaker_gpio.h"
static int16_t *replay_pcm;
static unsigned replay_pcm_samples,replay_pcm_target,replay_audio_sent;
static int replay_volume_db;
static int replay_audio_vb,replay_audio_device,replay_audio_channel,replay_codec_fd=-1;
static pthread_t replay_audio_thread;
static int replay_audio_thread_started,replay_audio_failed;
static atomic_int replay_audio_stop;
static double replay_audio_epoch;
static int replay_pcm_frame(const AVFrame *f,AVRational timebase) {
    if(f->sample_rate!=48000 || f->ch_layout.nb_channels!=1 || f->format!=AV_SAMPLE_FMT_S32P ||
       f->nb_samples<1 || f->nb_samples>8192 || !f->data[0] || f->best_effort_timestamp==AV_NOPTS_VALUE)return 1;
    int64_t start=av_rescale_q(f->best_effort_timestamp,timebase,(AVRational){1,48000});
    if(start < -8192 || start > replay_pcm_target+8192)return 1;
    const int32_t *data=(const int32_t *)f->data[0];
    for(int i=start<0?(int)-start:0;i<f->nb_samples && start+i<replay_pcm_target;i++) {
        if(start+i!=replay_pcm_samples)return 1;
        replay_pcm[replay_pcm_samples++]=(int16_t)(data[i]>>16);
    }
    return 0;
}
static int replay_pcm_drain(AVCodecContext *codec,AVFrame *frame,AVRational timebase) {
    int rc;
    while((rc=avcodec_receive_frame(codec,frame))>=0) {
        int bad=replay_pcm_frame(frame,timebase);av_frame_unref(frame);if(bad)return 1;
    }
    return rc!=AVERROR(EAGAIN) && rc!=AVERROR_EOF;
}
static int replay_pcm_prepare(AVFormatContext *format,int audio,AVCodecContext *codec,AVPacket *packet,AVFrame *frame) {
    unsigned duration=(unsigned)((format->duration+AV_TIME_BASE/2)/AV_TIME_BASE);
    if(duration!=5 && duration!=10 && duration!=15)return 1;
    replay_pcm_target=duration*48000;replay_pcm=malloc(replay_pcm_target*sizeof(*replay_pcm));
    if(!replay_pcm)return 1;
    int rc;AVRational timebase=format->streams[audio]->time_base;
    while((rc=av_read_frame(format,packet))>=0) {
        int bad=packet->flags&AV_PKT_FLAG_CORRUPT;
        if(packet->stream_index==audio)
            bad|=avcodec_send_packet(codec,packet)<0 || replay_pcm_drain(codec,frame,timebase);
        av_packet_unref(packet);if(bad)return 1;
    }
    if(rc!=AVERROR_EOF || avcodec_send_packet(codec,NULL)<0 || replay_pcm_drain(codec,frame,timebase) ||
       replay_pcm_samples!=replay_pcm_target || av_seek_frame(format,-1,0,AVSEEK_FLAG_BACKWARD)<0)return 1;
    unsigned peak=0;
    for(unsigned i=0;i<replay_pcm_samples;i++) {int n=replay_pcm[i];unsigned p=(unsigned)(n<0?-n:n);if(p>peak)peak=p;}
    /* Up to +6 dB for quiet recordings; retain peak headroom for loud clips. */
    const unsigned headroom[]={32767,29203,26027,23197,20674,18426,16422};
    replay_volume_db=0;
    while(replay_volume_db<6 && peak<=headroom[replay_volume_db+1])++replay_volume_db;
    printf("OET_REPLAY_GAIN peak=%u volume_db=%d\n",peak,replay_volume_db);
    printf("OET_REPLAY_PCM samples=%u duration=%u peak=%u checksum=%08x\n",replay_pcm_samples,duration,peak,
        av_adler32_update(1,(const uint8_t *)replay_pcm,replay_pcm_samples*2));
    return 0;
}
static int replay_audio_pool(void) {
    VB_CONFIG_S pools={0};pools.u32MaxPoolCnt=1;
    pools.astCommPool[0].u64BlkSize=4096;pools.astCommPool[0].u32BlkCnt=12;
    if(replay_mpi("audio_vb_config",HI_MPI_VB_SetConfig(&pools)) || replay_mpi("audio_vb_init",HI_MPI_VB_Init()))return 1;
    replay_audio_vb=1;return 0;
}
static int replay_audio_open(void) {
    replay_codec_fd=open("/dev/acodec",O_RDWR|O_CLOEXEC|O_NOFOLLOW);
    if(replay_codec_fd<0)return 1;
    ACODEC_VOL_CTRL left={0},right={0};
    if(ioctl(replay_codec_fd,ACODEC_GET_DACL_VOL,&left) ||
       ioctl(replay_codec_fd,ACODEC_GET_DACR_VOL,&right)) {
        perror("replay codec volume readback");return 1;
    }
    printf("OET_REPLAY_DAC before_reset left=%u mute=%u right=%u mute=%u\n",
        left.vol_ctrl,left.vol_ctrl_mute,right.vol_ctrl,right.vol_ctrl_mute);
    unsigned rate=ACODEC_FS_48000,zero=0;
    if(ioctl(replay_codec_fd,ACODEC_SOFT_RESET_CTRL) || ioctl(replay_codec_fd,ACODEC_SET_I2S1_FS,&rate) ||
       ioctl(replay_codec_fd,ACODEC_SET_PD_DACL,&zero) || ioctl(replay_codec_fd,ACODEC_SET_PD_DACR,&zero) ||
       ioctl(replay_codec_fd,ACODEC_SET_DACL_MUTE,&zero) || ioctl(replay_codec_fd,ACODEC_SET_DACR_MUTE,&zero)) {
        perror("replay codec");return 1;
    }
    AIO_ATTR_S a={0};a.enSamplerate=AUDIO_SAMPLE_RATE_48000;a.enBitwidth=AUDIO_BIT_WIDTH_16;
    a.enWorkmode=AIO_MODE_I2S_MASTER;a.enSoundmode=AUDIO_SOUND_MODE_MONO;
    a.u32EXFlag=1;a.u32FrmNum=12;a.u32PtNumPerFrm=960;a.u32ChnCnt=1;a.enI2sType=AIO_I2STYPE_INNERCODEC;
    if(replay_mpi("ao_attr",HI_MPI_AO_SetPubAttr(0,&a)) || replay_mpi("ao_enable",HI_MPI_AO_Enable(0)))return 1;
    replay_audio_device=1;
    if(replay_mpi("ao_channel",HI_MPI_AO_EnableChn(0,0)))return 1;
    replay_audio_channel=1;
    HI_S32 volume_readback=0;
    if(replay_mpi("ao_volume",HI_MPI_AO_SetVolume(0,replay_volume_db)) ||
       replay_mpi("ao_volume_readback",HI_MPI_AO_GetVolume(0,&volume_readback)) ||
       volume_readback!=replay_volume_db)return 1;
    if(ioctl(replay_codec_fd,ACODEC_GET_DACL_VOL,&left) ||
       ioctl(replay_codec_fd,ACODEC_GET_DACR_VOL,&right)) {
        perror("replay codec volume readback");return 1;
    }
    printf("OET_REPLAY_DAC active left=%u mute=%u right=%u mute=%u\n",
        left.vol_ctrl,left.vol_ctrl_mute,right.vol_ctrl,right.vol_ctrl_mute);
    if(speaker_open()) {perror("replay speaker enable");return 1;}
    printf("OET_REPLAY_AO_READY rate=48000 mono volume_db=%d\n",volume_readback);return 0;
}
static void *replay_audio_feed(void *unused) {
    (void)unused;
    for(unsigned offset=0;offset<replay_pcm_samples && !atomic_load(&replay_audio_stop);offset+=960) {
        double due=replay_audio_epoch+offset/48000.0-0.060;
        struct timespec deadline={(time_t)due,(long)((due-(time_t)due)*1e9)};
        int rc;
        while((rc=clock_nanosleep(CLOCK_MONOTONIC,TIMER_ABSTIME,&deadline,NULL))==EINTR && !atomic_load(&replay_audio_stop)) {}
        if(atomic_load(&replay_audio_stop))break;
        if(rc) {replay_audio_failed=1;break;}
        AUDIO_FRAME_S f={0};f.enBitwidth=AUDIO_BIT_WIDTH_16;f.enSoundmode=AUDIO_SOUND_MODE_MONO;
        f.u64VirAddr[0]=(HI_U8 *)(replay_pcm+offset);f.u32Len=1920;f.u32Seq=offset/960;
        f.u64TimeStamp=(HI_U64)offset*1000000/48000;
        if(replay_mpi("ao_send",HI_MPI_AO_SendFrame(0,0,&f,200))) {replay_audio_failed=1;break;}
        replay_audio_sent+=960;
    }
    return NULL;
}
static int replay_audio_start(double epoch) {
    replay_audio_epoch=epoch;
    if(pthread_create(&replay_audio_thread,NULL,replay_audio_feed,NULL))return 1;
    replay_audio_thread_started=1;return 0;
}
static int replay_audio_close(int aborting) {
    int bad=0;
    if(aborting)atomic_store(&replay_audio_stop,1);
    if(replay_audio_thread_started) {
        bad|=pthread_join(replay_audio_thread,NULL)!=0;
        bad|=replay_audio_failed || (!aborting && replay_audio_sent!=replay_pcm_samples);
        if(!aborting && !bad) {
            double deadline=seconds()+1;
            for(;;) {
                AO_CHN_STATE_S s={0};
                if(replay_mpi("ao_state",HI_MPI_AO_QueryChnStat(0,0,&s))) {bad=1;break;}
                if(!s.u32ChnBusyNum)break;
                if(seconds()>deadline) {bad=1;break;}
                struct timespec pause={0,10000000};nanosleep(&pause,NULL);
            }
        }
        printf("OET_REPLAY_AUDIO sent_samples=%u expected=%u result=%s\n",replay_audio_sent,replay_pcm_samples,bad?"ERROR":"OK");
    }
    bad|=speaker_close();
    if(replay_audio_channel)bad|=replay_mpi("ao_disable_channel",HI_MPI_AO_DisableChn(0,0));
    if(replay_audio_device)bad|=replay_mpi("ao_disable",HI_MPI_AO_Disable(0));
    if(replay_codec_fd>=0) {
        unsigned mute=1;
        bad|=ioctl(replay_codec_fd,ACODEC_SET_DACL_MUTE,&mute)!=0;
        bad|=ioctl(replay_codec_fd,ACODEC_SET_DACR_MUTE,&mute)!=0;
        bad|=close(replay_codec_fd)!=0;
    }
    free(replay_pcm);return bad;
}
