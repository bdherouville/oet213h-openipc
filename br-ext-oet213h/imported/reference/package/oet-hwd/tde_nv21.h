#ifndef OET_TDE_NV21_H
#define OET_TDE_NV21_H
#include "hi_tde_api.h"
/* Qualified board TDE path: interleaved VU, limited BT.601, opaque ARGB1555. */
static int oet_tde_nv21_resize(HI_U64 y, HI_U64 vu, unsigned width, unsigned height,
                              unsigned ystride, unsigned uvstride, HI_U64 output,
                              const TDE2_RECT_S *rectangle)
{
    TDE2_MB_S src={.enMbFmt=TDE2_MB_COLOR_FMT_JPG_YCbCr420MBP,
        .YPhyAddr=y,.CbCrPhyAddr=vu,.u32YWidth=width,.u32YHeight=height,
        .u32YStride=ystride,.u32CbCrStride=uvstride};
    TDE2_RECT_S sr={0,0,width,height};
    TDE2_SURFACE_S dst={.PhyAddr=output,.enColorFmt=TDE2_COLOR_FMT_ARGB1555,
        .u32Width=1024,.u32Height=600,.u32Stride=2048,.bAlphaMax255=HI_TRUE};
    TDE2_MBOPT_S opt={.enResize=TDE2_MBRESIZE_QUALITY_LOW,.bSetOutAlpha=HI_TRUE,.u8OutAlpha=255};
    TDE_HANDLE job=HI_TDE2_BeginJob();
    if(job<0)return job;
    int rc=HI_TDE2_MbBlit(job,&src,&sr,&dst,rectangle,&opt);
    if(!rc)rc=HI_TDE2_EndJob(job,HI_FALSE,HI_TRUE,100);
    if(rc) {HI_TDE2_CancelJob(job);HI_TDE2_Reset();}
    return rc;
}
#endif
