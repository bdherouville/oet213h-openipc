/* Mux local hardware H264/AAC without transcoding; preserve capture timestamps. */
#define _POSIX_C_SOURCE 200809L
#include <libavformat/avformat.h>
#include <libavutil/display.h>
#include <libavutil/intreadwrite.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int write_data(void *opaque,const uint8_t *data,int size)
{
    int fd=*(int *)opaque,done=0;
    while(done<size){ssize_t n=write(fd,data+done,size-done);if(n<0 && errno==EINTR)continue;if(n<=0)return AVERROR(errno?errno:EIO);done+=n;}
    return done;
}
static int64_t seek_data(void *opaque,int64_t offset,int whence)
{
    int fd=*(int *)opaque;
    if(whence==AVSEEK_SIZE){struct stat st;return fstat(fd,&st)?AVERROR(errno):st.st_size;}
    off_t n=lseek(fd,offset,whence);return n<0?AVERROR(errno):n;
}
int main(int argc,char **argv)
{
    int replay=argc==6 && !strcmp(argv[5],"--replay");
    if((argc!=5 && !replay) || argv[4][0]!='/'){fprintf(stderr,"Usage: oet-video-mux clip.h264 mic.aac capture.log /new.mp4 [--replay]\n");return 2;}
    int result=1,fd=-1,owned=0;char part[4096],line[2048];
    AVFormatContext *in[2]={0},*out=NULL;AVIOContext *io=NULL;AVPacket *packet=NULL;
    int64_t pts[1000],start=0,end=0;unsigned sizes[1000],count=0,audio_count=0,samples=0;
    FILE *log=fopen(argv[3],"r");if(!log)return 1;
    while(fgets(line,sizeof(line),log)){
        unsigned i,n,frames,bytes;int64_t t,last;
        const char *format=replay?"OET_REPLAY_H264_FRAME index=%u input_pts=%"SCNd64" bytes=%u":"OET_H264_FRAME index=%u input_pts=%"SCNd64" bytes=%u";
        if(sscanf(line,format,&i,&t,&n)==3){
            if(i!=count || count==1000 || !n || t<0 || (count && t<=pts[count-1]))goto log_bad;
            pts[count]=t;sizes[count++]=n;
        }
        if(sscanf(line,"OET_AUDIO_CAPTURE frames=%u bytes=%u first_pts=%"SCNd64" last_pts=%"SCNd64,&frames,&bytes,&t,&last)==4){
            if(audio_count++ || bytes%2 || frames*1920!=bytes || last<=t)goto log_bad;
            samples=bytes/2;start=t;
        }
    }
    if(ferror(log))goto log_bad;
    fclose(log);log=NULL;
    if(audio_count!=1 || (samples!=240000 && samples!=480000 && samples!=720000) || count<2)goto done;
    end=start+(int64_t)samples*1000000/48000;
    if(pts[0]>start || pts[count-1]<end)goto done;
    if(snprintf(part,sizeof(part),"%s.part",argv[4])>=(int)sizeof(part))goto done;
    for(int k=0;k<2;k++){
        if(avformat_open_input(&in[k],argv[k+1],av_find_input_format(k?"aac":"h264"),NULL)<0 ||
           avformat_find_stream_info(in[k],NULL)<0 || in[k]->nb_streams!=1)goto done;
    }
    AVCodecParameters *v=in[0]->streams[0]->codecpar,*a=in[1]->streams[0]->codecpar;
    if(v->codec_id!=AV_CODEC_ID_H264 || v->width!=(replay?1024:1920) || v->height!=(replay?576:1080) ||
       a->codec_id!=AV_CODEC_ID_AAC || a->sample_rate!=48000 || a->ch_layout.nb_channels!=1)goto done;
    if(avformat_alloc_output_context2(&out,NULL,"mp4",argv[4])<0)goto done;
    out->avoid_negative_ts=AVFMT_AVOID_NEG_TS_DISABLED;
    for(int k=0;k<2;k++){
        AVStream *s=avformat_new_stream(out,NULL);if(!s || avcodec_parameters_copy(s->codecpar,in[k]->streams[0]->codecpar)<0)goto done;
        s->codecpar->codec_tag=0;s->time_base=(AVRational){1,k?48000:1000000};
    }
    AVCodecParameters *video=out->streams[0]->codecpar;
    AVPacketSideData *rotation=av_packet_side_data_new(&video->coded_side_data,&video->nb_coded_side_data,AV_PKT_DATA_DISPLAYMATRIX,9*sizeof(int32_t),0);
    if(!rotation)goto done;
    av_display_rotation_set((int32_t *)rotation->data,-90); /* Same CCW orientation as preview. */
    fd=open(part,O_CREAT|O_EXCL|O_RDWR,0600);if(fd<0)goto done;owned=1;
    unsigned char *buffer=av_malloc(32768);if(!buffer)goto done;
    io=avio_alloc_context(buffer,32768,1,&fd,NULL,write_data,seek_data);if(!io){av_free(buffer);goto done;}
    out->pb=io;out->flags|=AVFMT_FLAG_CUSTOM_IO;
    AVDictionary *options=NULL;av_dict_set(&options,"use_editlist","1",0);
    int rc=avformat_write_header(out,&options);av_dict_free(&options);if(rc<0)goto done;
    packet=av_packet_alloc();if(!packet)goto done;
    for(int k=0;k<2;k++){
        unsigned index=0;
        while((rc=av_read_frame(in[k],packet))>=0){
            int64_t t,duration;
            if(!k){
                if(index>=count || packet->size!=(int)sizes[index])goto done;
                t=pts[index]-start;
                duration=index+1<count?pts[index+1]-pts[index]:40000;
                if(t>=end-start){av_packet_unref(packet);index++;continue;}
                if(duration>end-start-t)duration=end-start-t;
            }else{
                t=(int64_t)index*1024-2048;duration=1024;
                if(t>=samples){av_packet_unref(packet);index++;continue;}
                if(t+duration>samples)duration=samples-t;
                if(!index){uint8_t *skip=av_packet_new_side_data(packet,AV_PKT_DATA_SKIP_SAMPLES,10);if(!skip)goto done;memset(skip,0,10);AV_WL32(skip,2048);}
            }
            packet->pts=packet->dts=t;packet->duration=duration;packet->pos=-1;packet->stream_index=k;
            av_packet_rescale_ts(packet,(AVRational){1,k?48000:1000000},out->streams[k]->time_base);
            if(av_interleaved_write_frame(out,packet)<0)goto done;
            index++;
        }
        if(rc!=AVERROR_EOF || (!k && index!=count) || (k && index!=(samples+1023)/1024+2))goto done;
    }
    if(av_write_trailer(out)<0)goto done;
    avio_flush(io);if(io->error || fsync(fd))goto done;
    if(close(fd)){fd=-1;goto done;}fd=-1;
    if(link(part,argv[4]))goto done;
    if(unlink(part))goto done;owned=0;
    printf("OET_MP4_COMPLETE samples=%u duration_s=%u rotation_ccw=90\n",samples,samples/48000);result=0;
done:
    av_packet_free(&packet);
    if(out)avformat_free_context(out);
    if(io){av_freep(&io->buffer);avio_context_free(&io);}
    for(int k=0;k<2;k++)avformat_close_input(&in[k]);
    if(fd>=0)close(fd);
    if(owned)unlink(part);
    return result;
log_bad:
    fclose(log);return 1;
}
