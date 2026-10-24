/* Bounded H.264 trial reuses VI-owned frames and SYS/VB. No extra image copy. */
#include "mpi_venc.h"
#include <sys/select.h>
#include <errno.h>
static struct venc_output {
    int channel,created,receiving;
    unsigned width,height,bitrate,frames;
    FILE *file;
    const char *part,*final,*label;
} venc_outputs[]={
    {.channel=0,.width=OET_COLOR_WIDTH,.height=OET_COLOR_HEIGHT,.bitrate=4096,
     .part="clip.h264.part",.final="clip.h264",.label="OET_H264"},
#ifdef OET_H264_REPLAY
    {.channel=1,.width=1024,.height=576,.bitrate=1536,
     .part="replay.h264.part",.final="replay.h264",.label="OET_REPLAY_H264"},
#endif
};
static int venc_output_close(struct venc_output *v)
{
    int bad=0;
    if(v->receiving) bad|=vi_call(HI_MPI_VENC_StopRecvFrame(v->channel),"venc_stop");
    if(v->created) bad|=vi_call(HI_MPI_VENC_DestroyChn(v->channel),"venc_destroy");
    v->receiving=v->created=0;
    if(v->file) {bad|=fclose(v->file)!=0;v->file=NULL;unlink(v->part);}
    return bad;
}
static int venc_close(void)
{
    int bad=0;
    for(unsigned i=0;i<sizeof(venc_outputs)/sizeof(venc_outputs[0]);i++)bad|=venc_output_close(&venc_outputs[i]);
    return bad;
}
static int venc_output_open(struct venc_output *v)
{
    VENC_CHN_ATTR_S a={0};
    a.stVencAttr.enType=PT_H264;
    a.stVencAttr.u32MaxPicWidth=a.stVencAttr.u32PicWidth=v->width;
    a.stVencAttr.u32MaxPicHeight=a.stVencAttr.u32PicHeight=v->height;
    a.stVencAttr.u32BufSize=v->width*v->height*2;
    a.stVencAttr.u32Profile=0;a.stVencAttr.bByFrame=HI_TRUE;
    a.stRcAttr.enRcMode=VENC_RC_MODE_H264CBR;
    a.stRcAttr.stH264Cbr=(VENC_H264_CBR_S){.u32Gop=25,.u32StatTime=1,
        .u32SrcFrameRate=25,.fr32DstFrameRate=25,.u32BitRate=v->bitrate};
    a.stGopAttr.enGopMode=VENC_GOPMODE_NORMALP;a.stGopAttr.stNormalP.s32IPQpDelta=2;
    v->file=fopen(v->part,"wx");if(!v->file)return 1;
    if(vi_call(HI_MPI_VENC_CreateChn(v->channel,&a),"venc_create"))return 1;
    v->created=1;
    VENC_RECV_PIC_PARAM_S receive={.s32RecvPicNum=-1};
    if(vi_call(HI_MPI_VENC_StartRecvFrame(v->channel,&receive),"venc_start"))return 1;
    v->receiving=1;return 0;
}
static int venc_open(void)
{
    for(unsigned i=0;i<sizeof(venc_outputs)/sizeof(venc_outputs[0]);i++)if(venc_output_open(&venc_outputs[i]))return 1;
    return 0;
}
static int venc_output_frame(struct venc_output *v,const VIDEO_FRAME_INFO_S *frame)
{
    if(frame->stVFrame.u32Width!=v->width || frame->stVFrame.u32Height!=v->height ||
       frame->stVFrame.enPixelFormat!=PIXEL_FORMAT_YVU_SEMIPLANAR_420 ||
       frame->stVFrame.enCompressMode!=COMPRESS_MODE_NONE)return 1;
    if(vi_call(HI_MPI_VENC_SendFrame(v->channel,frame,1000),"venc_send"))return 1;
    int fd=HI_MPI_VENC_GetFd(v->channel);if(fd<0 || fd>=FD_SETSIZE)return 1;
    fd_set readset;
    struct timeval wait={.tv_sec=2};
    int ready;
    do {
        FD_ZERO(&readset);FD_SET(fd,&readset);
        ready=select(fd+1,&readset,NULL,NULL,&wait);
    } while(ready<0 && errno==EINTR); /* Finish the submitted frame before honoring stop. */
    if(ready!=1)return 1;
    VENC_CHN_STATUS_S status={0};
    if(vi_call(HI_MPI_VENC_QueryStatus(v->channel,&status),"venc_status") || !status.u32CurPacks || status.u32CurPacks>64)return 1;
    VENC_PACK_S packs[64];VENC_STREAM_S stream={.pstPack=packs,.u32PackCount=status.u32CurPacks};
    if(vi_call(HI_MPI_VENC_GetStream(v->channel,&stream,HI_FALSE),"venc_get"))return 1;
    int bad=stream.u32PackCount>64;unsigned bytes=0;
    for(unsigned i=0;!bad && i<stream.u32PackCount;i++) {
        VENC_PACK_S *p=&packs[i];
        if(!p->pu8Addr || p->u32Offset>p->u32Len || p->u32Len>v->width*v->height*2u) {bad=1;break;}
        unsigned n=p->u32Len-p->u32Offset;
        bad=fwrite(p->pu8Addr+p->u32Offset,1,n,v->file)!=n;bytes+=n;
    }
    printf("%s_FRAME index=%u input_pts=%llu bytes=%u\n",v->label,v->frames,
        (unsigned long long)frame->stVFrame.u64PTS,bytes);
    bad|=vi_call(HI_MPI_VENC_ReleaseStream(v->channel,&stream),"venc_release");
    if(!bad && bytes)v->frames++;else bad=1;
    return bad;
}
static int venc_frame(const VIDEO_FRAME_INFO_S *frame)
{
    int bad=venc_output_frame(&venc_outputs[0],frame);
#ifdef OET_H264_REPLAY
    VIDEO_FRAME_INFO_S replay={0};
    if(!bad) {
        HI_S32 acquired=HI_MPI_VPSS_GetChnFrame(0,1,&replay,1200);
        /* Finish the pair if the stop signal interrupted its second wait.
         * One retry keeps shutdown bounded; real SDK errors still fail. */
        if(acquired==HI_FAILURE && errno==EINTR)
            acquired=HI_MPI_VPSS_GetChnFrame(0,1,&replay,1200);
        if(vi_call(acquired,"vpss_replay_get"))return 1;
        bad=venc_output_frame(&venc_outputs[1],&replay);
        bad|=vi_call(HI_MPI_VPSS_ReleaseChnFrame(0,1,&replay),"vpss_replay_release");
    }
#endif
    return bad;
}
static int venc_publish(unsigned expected)
{
    int bad=0;
    for(unsigned i=0;i<sizeof(venc_outputs)/sizeof(venc_outputs[0]);i++) {
        struct venc_output *v=&venc_outputs[i];
        if(v->frames!=expected || !v->file || fflush(v->file) || fsync(fileno(v->file)))return 1;
        bad|=fclose(v->file)!=0;v->file=NULL;
    }
    bad|=venc_close();
    for(unsigned i=0;i<sizeof(venc_outputs)/sizeof(venc_outputs[0]);i++) {
        struct venc_output *v=&venc_outputs[i];
        if(!bad && link(v->part,v->final))bad=1;
        if(unlink(v->part))bad=1;
    }
    if(!bad)for(unsigned i=0;i<sizeof(venc_outputs)/sizeof(venc_outputs[0]);i++)
        printf("%s_COMPLETE frames=%u\n",venc_outputs[i].label,venc_outputs[i].frames);
    return bad;
}
