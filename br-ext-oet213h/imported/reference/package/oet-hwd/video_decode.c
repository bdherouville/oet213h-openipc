/* Replay engine qualification: decode both tracks and prepare portrait pixels.
 * --check is software only; --tde-check explicitly owns SYS/TDE in a RAM trial. */
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include <errno.h>
#include <stdio.h>
#include <stdint.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/adler32.h>
#include <libswscale/swscale.h>
#include "../oet-preview/oet_preview_rotate.h"
static double seconds(void);
#ifdef OET_REPLAY_TDE
#include "video_tde.h"
#include "video_fb.h"
#include "video_audio.h"
#endif
static int use_tde,use_fb,use_audio,pcm_check;
static AVRational video_timebase;
#ifdef OET_REPLAY_TDE
static int64_t last_video_pts=AV_NOPTS_VALUE;
#endif
static int64_t clip_duration;
static const char *poster_path;
static int64_t poster_target;
static int poster_done;
static double play_epoch,max_late;
static double presentation_wait_seconds,framebuffer_copy_seconds,framebuffer_pan_seconds;
static unsigned displayed,dropped;
_Static_assert(ATOMIC_INT_LOCK_FREE==2,"signal cancellation requires lock-free int");
static _Atomic int stopped;
static void stop(int signal_number) {(void)signal_number;stopped=1;}
#ifdef OET_REPLAY_TDE
static unsigned submitted;
#include "video_present.h"
#endif

static uint16_t landscape[1024*600],portrait[600*1024];
static uint8_t scaled_yuv[1024*576*3/2],bgra[1024*576*4];
static unsigned frames;
static int source_width,source_height;
static uint64_t samples;
static uint32_t checksum=1;
static struct SwsContext *scale;
static struct SwsContext *convert;
static double scale_seconds;
static double setup_seconds, resize_seconds, rotate_seconds, checksum_seconds;
static int last_format=-1,last_full=-1,last_space=-1;
static double seconds(void) {
    struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec+t.tv_nsec/1e9;
}
static int wait_until(double target) {
    struct timespec deadline={(time_t)target,(long)((target-(time_t)target)*1e9)};
    int rc;
    while((rc=clock_nanosleep(CLOCK_MONOTONIC,TIMER_ABSTIME,&deadline,NULL))==EINTR && !stopped) {}
    return stopped || rc!=0;
}
static int snapshot(void) {
    if(poster_path) {
        char temporary[4096];
        if(snprintf(temporary,sizeof(temporary),"%s.part",poster_path)>=(int)sizeof(temporary))return 1;
        int fd=open(temporary,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW,0600);
        if(fd<0)return 1;
        FILE *file=fdopen(fd,"wb");
        if(!file){close(fd);unlink(temporary);return 1;}
        int bad=0;
        for(unsigned y=0;y<1024 && !bad;y++) {
            uint8_t row[600*2];
            for(unsigned x=0;x<600;x++) {
                unsigned p=portrait[y*600+x];
                unsigned rgb=((p&0x7fe0)<<1)|(p&31)|((p>>4)&32);
                row[2*x]=rgb;row[2*x+1]=rgb>>8;
            }
            bad=fwrite(row,1,sizeof(row),file)!=sizeof(row);
        }
        bad|=fclose(file)!=0;
        if(!bad && rename(temporary,poster_path))bad=1;
        if(bad)unlink(temporary);
        poster_done=!bad;
        return bad;
    }
    const char *path=getenv("OET_REPLAY_SNAPSHOT");
    if(!path || frames!=1)return 0;
    if(path[0]!='/')return 1;
    int fd=open(path,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW,0600);
    if(fd<0)return 1;
    FILE *file=fdopen(fd,"wb");
    if(!file) {close(fd);return 1;}
    int bad=fputs("P6\n600 1024\n255\n",file)==EOF;
    for(unsigned y=0;y<1024 && !bad;y++) {
        uint8_t row[600*3];
        for(unsigned x=0;x<600;x++) {
            unsigned p=portrait[y*600+x];
            row[3*x]=((p>>10)&31)*255/31;row[3*x+1]=((p>>5)&31)*255/31;row[3*x+2]=(p&31)*255/31;
        }
        bad=fwrite(row,1,sizeof(row),file)!=sizeof(row);
    }
    bad|=fclose(file)!=0;
    return bad;
}
static int decoded(AVFrame *frame,int video) {
    if(!video) {
        if(frame->sample_rate!=48000 || frame->ch_layout.nb_channels!=1 || frame->nb_samples<1)return 1;
        samples+=(unsigned)frame->nb_samples;
        return samples>48000*20;
    }
    if(frame->width!=source_width || frame->height!=source_height || ++frames>700)return 1;
    if(poster_path) {
        if(frame->best_effort_timestamp==AV_NOPTS_VALUE)return 1;
        int64_t pts=av_rescale_q(frame->best_effort_timestamp,video_timebase,AV_TIME_BASE_Q);
        if(poster_done || pts<poster_target)return 0;
        printf("OET_VIDEO_POSTER target_us=%lld pts_us=%lld\n",(long long)poster_target,(long long)pts);
    }
    double start=seconds();
#ifdef OET_REPLAY_TDE
    if(use_tde) {
        double target=0;
        if(use_fb) {
            if(frame->best_effort_timestamp==AV_NOPTS_VALUE)return 1;
            int64_t pts=av_rescale_q(frame->best_effort_timestamp,video_timebase,AV_TIME_BASE_Q);
            if(pts<0 || pts>clip_duration || (last_video_pts!=AV_NOPTS_VALUE && pts<last_video_pts))return 1;
            last_video_pts=pts;
            if(!play_epoch) {
                play_epoch=seconds();
                if(use_audio && replay_audio_start(play_epoch))return 1;
            }
            target=play_epoch+pts/1e6;
            if(frames<=3 || frames==111)printf("OET_REPLAY_PTS frame=%u pts_us=%lld elapsed=%.6f\n",frames,(long long)pts,seconds()-play_epoch);
            if(submitted && seconds()-target>0.045) {dropped++;return 0;}
        }
        if(replay_tde_frame(frame,portrait))return 1;
        if(!use_fb || !submitted)checksum=av_adler32_update(checksum,(const uint8_t *)portrait,sizeof(portrait));
        scale_seconds+=seconds()-start;
        if(use_fb) {
            if(replay_present_submit(portrait,target))return 1;
            submitted++;
        }
        return snapshot();
    }
#endif
    enum AVPixelFormat input=frame->format;
    int full=frame->color_range==AVCOL_RANGE_JPEG || input==AV_PIX_FMT_YUVJ420P;
    if(input==AV_PIX_FMT_YUVJ420P)input=AV_PIX_FMT_YUV420P;
    int space=frame->colorspace==AVCOL_SPC_BT709?SWS_CS_ITU709:SWS_CS_ITU601;
    if(!scale || last_format!=(int)input || last_full!=full || last_space!=space) {
        scale=sws_getCachedContext(scale,source_width,source_height,input,1024,576,AV_PIX_FMT_YUV420P,SWS_FAST_BILINEAR,NULL,NULL,NULL);
        convert=sws_getCachedContext(convert,1024,576,AV_PIX_FMT_YUV420P,1024,576,AV_PIX_FMT_BGRA,SWS_BILINEAR,NULL,NULL,NULL);
        if(!scale || !convert)return 1;
        const int *coeff=sws_getCoefficients(space);
        if(sws_setColorspaceDetails(scale,coeff,full,coeff,full,0,1<<16,1<<16)<0 ||
           sws_setColorspaceDetails(convert,coeff,full,coeff,1,0,1<<16,1<<16)<0)return 1;
        last_format=input;last_full=full;last_space=space;
    }
    double mark=seconds();setup_seconds+=mark-start;
    uint8_t *out[]={scaled_yuv,scaled_yuv+1024*576,scaled_yuv+1024*576*5/4,NULL};
    int strides[]={1024,512,512,0};
    if(sws_scale(scale,(const uint8_t *const *)frame->data,frame->linesize,0,source_height,out,strides)!=576)return 1;
    uint8_t *rgb[]={bgra,NULL,NULL,NULL};int rgb_strides[]={4096,0,0,0};
    /* FFmpeg 7.1.2 ARM unscaled NEON wrapper returns 0 after writing srcSliceH rows. */
    int converted=sws_scale(convert,(const uint8_t *const *)out,strides,0,576,rgb,rgb_strides);
    if(converted!=0 && converted!=576)return 1;
    resize_seconds+=seconds()-mark;mark=seconds();
    for(unsigned i=0;i<1024*576;i++) {
        const uint8_t *p=bgra+4*i;
        landscape[12*1024+i]=0x8000|((p[2]>>3)<<10)|((p[1]>>3)<<5)|(p[0]>>3);
    }
    oet_preview_rotate_ccw(landscape,portrait);
    for(unsigned i=0;i<600*1024;i++)portrait[i]|=0x8000;
    rotate_seconds+=seconds()-mark;mark=seconds();
    checksum=av_adler32_update(checksum,(const uint8_t *)portrait,sizeof(portrait));
    checksum_seconds+=seconds()-mark;
    scale_seconds+=seconds()-start;
    return snapshot();
}
static int drain(AVCodecContext *codec,AVFrame *frame,int video) {
    int rc;
    while((rc=avcodec_receive_frame(codec,frame))>=0) {
        if(decoded(frame,video))return 1;
        av_frame_unref(frame);
    }
    return rc!=AVERROR(EAGAIN) && rc!=AVERROR_EOF;
}
int main(int argc,char **argv) {
    if(argc<3 || argv[2][0]!='/')return 2;
    if(!strcmp(argv[1],"--poster")) {
        if(argc!=4 || argv[3][0]!='/')return 2;
        poster_path=argv[3];
    } else if(argc!=3)return 2;
#ifdef OET_REPLAY_TDE
    pcm_check=!strcmp(argv[1],"--pcm-check");
    use_audio=pcm_check || !strcmp(argv[1],"--play-audio");
    use_fb=!strcmp(argv[1],"--play") || (use_audio && !pcm_check);
    use_tde=use_fb || !strcmp(argv[1],"--tde-check");
#endif
    if(!use_tde && !pcm_check && !poster_path && strcmp(argv[1],"--check"))return 2;
    signal(SIGINT,stop);signal(SIGTERM,stop);
    int fd=open(argv[2],O_RDONLY|O_CLOEXEC|O_NOFOLLOW);struct stat st;
    if(fd<0 || fstat(fd,&st) || !S_ISREG(st.st_mode) || st.st_size<12 || st.st_size>32*1024*1024)return 2;
    AVFormatContext *format=NULL;AVCodecContext *codecs[2]={0};AVPacket *packet=av_packet_alloc();AVFrame *frame=av_frame_alloc();
    int video=-1,audio=-1,bad=1;char source[64];snprintf(source,sizeof(source),"/proc/self/fd/%d",fd);
    if(!packet || !frame)goto done;
    if(avformat_open_input(&format,source,NULL,NULL)<0 || avformat_find_stream_info(format,NULL)<0 || format->nb_streams!=2)goto done;
    printf("OET_DECODE_INPUT duration_us=%lld streams=%u\n",(long long)format->duration,format->nb_streams);
    /* Container sample durations can extend one AAC frame beyond nominal clip length. */
    int64_t nominal=((format->duration+AV_TIME_BASE/2)/AV_TIME_BASE)*AV_TIME_BASE;
    if((nominal!=5*AV_TIME_BASE && nominal!=10*AV_TIME_BASE && nominal!=15*AV_TIME_BASE) ||
       llabs(format->duration-nominal)>25000)goto done;
    clip_duration=format->duration;
    for(unsigned i=0;i<2;i++) {
        AVCodecParameters *p=format->streams[i]->codecpar;
        if(p->codec_id==AV_CODEC_ID_H264 && ((p->width==1920 && p->height==1080) || (p->width==1024 && p->height==576)) && video<0) {
            video=(int)i;source_width=p->width;source_height=p->height;
        }
        else if(p->codec_id==AV_CODEC_ID_AAC && p->sample_rate==48000 && p->ch_layout.nb_channels==1 && audio<0)audio=(int)i;
        else goto done;
        const AVCodec *decoder=p->codec_id==AV_CODEC_ID_AAC?avcodec_find_decoder_by_name("aac_fixed"):avcodec_find_decoder(p->codec_id);
        if(!decoder || !(codecs[i]=avcodec_alloc_context3(decoder)) || avcodec_parameters_to_context(codecs[i],p)<0)goto done;
        codecs[i]->thread_count=2;codecs[i]->err_recognition=AV_EF_EXPLODE;
        codecs[i]->pkt_timebase=format->streams[i]->time_base;
        if(avcodec_open2(codecs[i],decoder,NULL)<0)goto done;
        printf("OET_DECODE_CODEC stream=%u decoder=%s\n",i,decoder->name);
    }
    video_timebase=format->streams[video]->time_base;
    if(poster_path) {
        poster_target=nominal*4/5;
        int64_t target=av_rescale_q(poster_target,AV_TIME_BASE_Q,video_timebase);
        if(av_seek_frame(format,video,target,AVSEEK_FLAG_BACKWARD)<0)goto done;
        avcodec_flush_buffers(codecs[video]);
    }
#ifdef OET_REPLAY_TDE
    if(use_audio) {
        if(replay_pcm_prepare(format,audio,codecs[audio],packet,frame))goto done;
        samples=replay_pcm_samples;
        if(pcm_check) {bad=0;goto done;}
        if(replay_audio_pool())goto done;
    }
    if(use_tde && replay_tde_open())goto done;
    if(use_tde)puts("OET_REPLAY_TDE_READY");
    if(use_fb && replay_fb_open())goto done;
    if(use_fb && replay_present_open())goto done;
    if(use_audio && replay_audio_open())goto done;
#endif
    struct timespec start,end;clock_gettime(CLOCK_MONOTONIC,&start);
    int rc=AVERROR_EXIT;bad=0;double read_seconds=0,codec_seconds[2]={0};
    while(!stopped && !poster_done) {
        double mark=seconds();rc=av_read_frame(format,packet);read_seconds+=seconds()-mark;
        if(rc<0)break;
        int i=packet->stream_index;
        if((use_audio || poster_path) && i==audio) {av_packet_unref(packet);continue;}
        mark=seconds();
        if(i<0 || i>1 || (packet->flags&AV_PKT_FLAG_CORRUPT) || avcodec_send_packet(codecs[i],packet)<0 || drain(codecs[i],frame,i==video))bad=1;
        if(i>=0 && i<2)codec_seconds[i]+=seconds()-mark;
        av_packet_unref(packet);if(bad)break;
    }
    if(stopped || (!poster_done && rc!=AVERROR_EOF))bad=1;
    for(int i=0;i<2 && !bad && !poster_done;i++) {
        if((use_audio || poster_path) && i==audio)continue;
        double mark=seconds();
        if(avcodec_send_packet(codecs[i],NULL)<0 || drain(codecs[i],frame,i==video))bad=1;
        codec_seconds[i]+=seconds()-mark;
    }
#ifdef OET_REPLAY_TDE
    if(use_fb)bad|=replay_present_close(bad || stopped);
#endif
    if(use_fb && !bad && wait_until(play_epoch+clip_duration/1e6))bad=1;
    clock_gettime(CLOCK_MONOTONIC,&end);
    double elapsed=end.tv_sec-start.tv_sec+(end.tv_nsec-start.tv_nsec)/1e9;
    if(!frames || (poster_path?!poster_done:!samples) || elapsed<=0)bad=1;
    if(use_fb)printf("OET_REPLAY_SCREEN displayed=%u dropped=%u timeline_seconds=%.6f max_late_ms=%.3f checksum_scope=first\n",displayed,dropped,seconds()-play_epoch,max_late*1000);
    if(use_fb)printf("OET_PRESENT_COST wait=%.6f copy=%.6f pan=%.6f\n",presentation_wait_seconds,framebuffer_copy_seconds,framebuffer_pan_seconds);
    printf("OET_PIXEL_COST setup=%.6f resize_convert=%.6f rotate=%.6f checksum=%.6f\n",setup_seconds,resize_seconds,rotate_seconds,checksum_seconds);
    printf("OET_DECODE_COST read=%.6f video_including_scale=%.6f scale_rotate_checksum=%.6f audio=%.6f\n",read_seconds,codec_seconds[video],scale_seconds,codec_seconds[audio]);
    printf("OET_VIDEO_DECODE frames=%u audio_samples=%llu seconds=%.6f fps=%.3f result=%s pixels=576x1024+12px checksum=%08x\n",frames,(unsigned long long)samples,elapsed,frames/elapsed,bad?"ERROR":"OK",checksum);
done:
#ifdef OET_REPLAY_TDE
    if(use_fb)bad|=replay_present_close(1);
    if(use_audio)bad|=replay_audio_close(bad || stopped);
    if(use_fb)bad|=replay_fb_close();
    if(use_tde) {bad|=replay_tde_close();puts("OET_REPLAY_TDE_RELEASED");}
    if(replay_audio_vb)bad|=replay_mpi("audio_vb_exit",HI_MPI_VB_Exit());
#endif
    sws_freeContext(scale);sws_freeContext(convert);av_frame_free(&frame);av_packet_free(&packet);
    for(int i=0;i<2;i++)avcodec_free_context(&codecs[i]);
    avformat_close_input(&format);
    int advice=posix_fadvise(fd,0,0,POSIX_FADV_DONTNEED);
    printf("OET_REPLAY_CACHE_RELEASE rc=%d\n",advice);
    close(fd);return bad || advice?1:0;
}
