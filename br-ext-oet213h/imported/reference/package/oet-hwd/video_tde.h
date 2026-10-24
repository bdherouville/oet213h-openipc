#include "mpi_sys.h"
#include "tde_nv21.h"
void oet_replay_nv21(uint8_t *destination,const uint8_t *const planes[3],const int strides[3],unsigned width,unsigned height,int full);
void oet_replay_rotate(const uint16_t *source,uint16_t *destination);
static HI_U64 replay_input_phys,replay_output_phys;
static void *replay_input,*replay_output;
static int replay_sys,replay_tde;
static double replay_copy_seconds,replay_dma_seconds,replay_rotate_seconds;
static int replay_mpi(const char *name,int rc) {
    if(rc)fprintf(stderr,"OET_REPLAY_MPI %s rc=%#x\n",name,(unsigned)rc);
    return rc!=0;
}
static int replay_tde_close(void) {
    int bad=0;
    printf("OET_TDE_COST input_copy=%.6f dma_flush_resize=%.6f rotate=%.6f\n",replay_copy_seconds,replay_dma_seconds,replay_rotate_seconds);
    if(replay_tde)HI_TDE2_Close();
    if(replay_output)bad|=replay_mpi("free_output",HI_MPI_SYS_MmzFree(replay_output_phys,replay_output));
    if(replay_input)bad|=replay_mpi("free_input",HI_MPI_SYS_MmzFree(replay_input_phys,replay_input));
    if(replay_sys)bad|=replay_mpi("sys_exit",HI_MPI_SYS_Exit());
    return bad;
}
static int replay_tde_open(void) {
    if(replay_mpi("sys_init",HI_MPI_SYS_Init()))return 1;
    replay_sys=1;
    if(replay_mpi("tde_open",HI_TDE2_Open()))return 1;
    replay_tde=1;
    if(replay_mpi("alloc_input",HI_MPI_SYS_MmzAlloc_Cached(&replay_input_phys,&replay_input,"replay-yuv",NULL,1920*1080*3/2)) ||
       replay_mpi("alloc_output",HI_MPI_SYS_MmzAlloc_Cached(&replay_output_phys,&replay_output,"replay-rgb",NULL,1024*600*2)))return 1;
    if(replay_input_phys<0x90000000ULL || replay_input_phys>0x94000000ULL-1920*1080*3/2 ||
       replay_output_phys<0x90000000ULL || replay_output_phys>0x94000000ULL-1024*600*2)return 1;
    for(unsigned i=0;i<1024*600;i++)((uint16_t *)replay_output)[i]=0x8000;
    return replay_mpi("init_flush",HI_MPI_SYS_MmzFlushCache(replay_output_phys,replay_output,1024*600*2));
}
static int replay_tde_frame(const AVFrame *frame,uint16_t *portrait) {
    unsigned width=frame->width,height=frame->height,bytes=width*height*3/2;
    if(!((width==1920 && height==1080) || (width==1024 && height==576)))return 1;
    if(frame->linesize[0]<(int)width || frame->linesize[1]<(int)(width/2) || frame->linesize[2]<(int)(width/2))return 1;
    if((frame->format!=AV_PIX_FMT_YUV420P && frame->format!=AV_PIX_FMT_YUVJ420P) ||
       (frame->colorspace!=AVCOL_SPC_UNSPECIFIED && frame->colorspace!=AVCOL_SPC_BT470BG && frame->colorspace!=AVCOL_SPC_SMPTE170M))return 1;
    int full=frame->color_range==AVCOL_RANGE_JPEG || frame->format==AV_PIX_FMT_YUVJ420P;
    double mark=seconds();
    oet_replay_nv21(replay_input,(const uint8_t *const *)frame->data,frame->linesize,width,height,full);
    replay_copy_seconds+=seconds()-mark;mark=seconds();
    if(replay_mpi("input_flush",HI_MPI_SYS_MmzFlushCache(replay_input_phys,replay_input,bytes)))return 1;
    TDE2_RECT_S rectangle={0,12,1024,576};
    if(replay_mpi("resize",oet_tde_nv21_resize(replay_input_phys,replay_input_phys+width*height,width,height,width,width,replay_output_phys,&rectangle)) ||
       replay_mpi("output_flush",HI_MPI_SYS_MmzFlushCache(replay_output_phys,replay_output,1024*600*2)))return 1;
    replay_dma_seconds+=seconds()-mark;mark=seconds();
    oet_replay_rotate(replay_output,portrait);
    replay_rotate_seconds+=seconds()-mark;
    return 0;
}
