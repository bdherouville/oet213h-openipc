/* One bounded RAW pipe capture. Host runner owns the board and RAM directory.
 * The Bayer frame is an acquisition milestone, not a qualified color pipeline. */
#include "hi_common.h"
#include "hi_comm_sys.h"
#include "hi_comm_vb.h"
#include "hi_comm_vi.h"
#include "mpi_sys.h"
#include "mpi_vb.h"
#include "mpi_vi.h"
#ifdef OET_JPEG_CAPTURE
#ifdef OET_FB_PREVIEW
static void preview_processing(unsigned done, unsigned total);
#define OET_JPEG_PROGRESS(done,total) preview_processing(done,total)
#endif
#include "jpeg_nv21.h"
#endif
#ifndef OET_COLOR_WIDTH
#define OET_COLOR_WIDTH 1920
#define OET_COLOR_HEIGHT 1080
#endif
static int vi_vb, vi_sys, vi_dev, vi_pipe, vi_running, vi_dump, vi_channel;
#ifdef OET_H264_PORTRAIT
static int vi_rotated;
#endif
static int vi_call(HI_S32 rc, const char *name)
{
    if (preview_live && rc == HI_SUCCESS) return 0;
    printf("OET_VI %s rc=0x%08x\n", name, (unsigned)rc);
    fflush(stdout);
    return rc != HI_SUCCESS;
}
#ifdef OET_ISP_CAPTURE
#include "isp_native_capture.h"
#include "nv21_patch.h"
#endif
#ifdef OET_FB_PREVIEW
#include "fb_native_preview.h"
#endif
#ifdef OET_VPSS_PREVIEW
#include "vpss_native_preview.h"
#endif
#ifdef OET_H264_CAPTURE
#include "venc_native_capture.h"
#endif
static int vi_cleanup(void)
{
    int failed = 0;
    VI_DUMP_ATTR_S dump = {0};
#ifdef OET_H264_CAPTURE
    failed |= venc_close();
#endif
#ifdef OET_VPSS_PREVIEW
    failed |= preview_vpss_close();
#endif
#ifdef OET_FB_PREVIEW
    failed |= preview_close();
#endif
#ifdef OET_ISP_CAPTURE
    failed |= isp_cleanup();
#endif
    if (vi_dump) failed |= vi_call(HI_MPI_VI_SetPipeDumpAttr(0, &dump), "dump_off");
#ifdef OET_H264_PORTRAIT
    if (vi_rotated) failed |= vi_call(HI_MPI_VI_SetChnRotation(0, 0, ROTATION_0), "channel_rotation_restore");
#endif
    if (vi_channel) failed |= vi_call(HI_MPI_VI_DisableChn(0, 0), "disable_channel");
    if (vi_running) failed |= vi_call(HI_MPI_VI_StopPipe(0), "stop_pipe");
    if (vi_pipe) failed |= vi_call(HI_MPI_VI_DestroyPipe(0), "destroy_pipe");
    if (vi_dev) failed |= vi_call(HI_MPI_VI_DisableDev(0), "disable_dev");
    if (vi_sys) failed |= vi_call(HI_MPI_SYS_Exit(), "sys_exit");
    if (vi_vb) failed |= vi_call(HI_MPI_VB_Exit(), "vb_exit");
    if (!failed) puts("OET_VI_CLEANUP_OK");
    return failed;
}
static int vi_start(void)
{
    VB_CONFIG_S vb = {0};
    VI_DEV_ATTR_S dev = {0};
    VI_DEV_BIND_PIPE_S bind = {0};
    VI_PIPE_ATTR_S pipe = {0};
    VI_VPSS_MODE_S mode = {0};
    vb.u32MaxPoolCnt = 1;
    vb.astCommPool[0].u64BlkSize = 1920 * 1080 * 2;
    vb.astCommPool[0].u32BlkCnt = 4;
#ifdef OET_VPSS_PREVIEW
    vb.astCommPool[0].u32BlkCnt = 6;
#endif
#ifdef OET_ISP_CAPTURE
    vb.u32MaxPoolCnt = 2;
    vb.astCommPool[0].u32BlkCnt = 3;
    vb.astCommPool[1].u64BlkSize = 1920 * 1080 * 3 / 2;
#ifdef OET_H264_PORTRAIT
    vb.astCommPool[1].u64BlkSize = 1088 * 1920 * 3 / 2;
#endif
    vb.astCommPool[1].u32BlkCnt = 8;
    if (getenv("OET_AUDIO_SHARED_POOL")) {
        vb.u32MaxPoolCnt = 3;
        vb.astCommPool[2].u64BlkSize = 4096;
        vb.astCommPool[2].u32BlkCnt = 8;
    }
#endif
    if (vi_call(HI_MPI_VB_SetConfig(&vb), "vb_config")) return 1;
    if (vi_call(HI_MPI_VB_Init(), "vb_init")) return 1;
    vi_vb = 1;
    if (vi_call(HI_MPI_SYS_Init(), "sys_init")) return 1;
    vi_sys = 1;
    for (unsigned i = 0; i < VI_MAX_PIPE_NUM; ++i) mode.aenMode[i] = VI_OFFLINE_VPSS_OFFLINE;
#if defined(OET_VPSS_PREVIEW) || defined(OET_H264_PORTRAIT)
    mode.aenMode[0] = VI_ONLINE_VPSS_OFFLINE;
#endif
    if (vi_call(HI_MPI_SYS_SetVIVPSSMode(&mode), "vi_vpss_mode")) return 1;
    printf("OET_VI_VPSS_MODE pipe=0 mode=%d\n", mode.aenMode[0]);
    dev.enIntfMode = VI_MODE_MIPI;
    dev.enDataRate = DATA_RATE_X1;
    dev.enWorkMode = VI_WORK_MODE_1Multiplex;
    dev.enScanMode = VI_SCAN_PROGRESSIVE;
    dev.au32ComponentMask[0] = 0xFFF00000;
    dev.enDataSeq = VI_DATA_SEQ_YUYV;
    dev.stSynCfg.enVsync = VI_VSYNC_PULSE;
    dev.stSynCfg.enVsyncNeg = VI_VSYNC_NEG_LOW;
    dev.stSynCfg.enHsync = VI_HSYNC_VALID_SINGNAL;
    dev.stSynCfg.enHsyncNeg = VI_HSYNC_NEG_HIGH;
    dev.stSynCfg.enVsyncValid = VI_VSYNC_VALID_SINGAL;
    dev.stSynCfg.enVsyncValidNeg = VI_VSYNC_VALID_NEG_HIGH;
    dev.enInputDataType = VI_DATA_TYPE_RGB;
    dev.stSize.u32Width = 1920;
    dev.stSize.u32Height = 1080;
    dev.stWDRAttr.enWDRMode = WDR_MODE_NONE;
    dev.stWDRAttr.u32CacheLine = 1080;
    for (unsigned i = 0; i < VI_MAX_ADCHN_NUM; ++i) dev.as32AdChnId[i] = -1;
    if (vi_call(HI_MPI_VI_SetDevAttr(0, &dev), "dev_attr")) return 1;
    if (vi_call(HI_MPI_VI_EnableDev(0), "enable_dev")) return 1;
    vi_dev = 1;
    bind.u32Num = 1;
    bind.PipeId[0] = 0;
    if (vi_call(HI_MPI_VI_SetDevBindPipe(0, &bind), "bind_pipe")) return 1;
    pipe.enPipeBypassMode = VI_PIPE_BYPASS_NONE;
    /* RAW input follows the normal ISP front-end; dump remains RAW and no
     * processed channel is enabled. Do not leave reference format as RGB888
     * merely because the optional NR processing itself is disabled. */
    pipe.bIspBypass = HI_FALSE;
    pipe.u32MaxW = 1920;
    pipe.u32MaxH = 1080;
    pipe.enPixFmt = PIXEL_FORMAT_RGB_BAYER_12BPP;
    pipe.enCompressMode = COMPRESS_MODE_NONE;
    pipe.enBitWidth = DATA_BITWIDTH_12;
    pipe.stNrAttr.enPixFmt = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    pipe.stNrAttr.enBitWidth = DATA_BITWIDTH_8;
    pipe.stNrAttr.enNrRefSource = VI_NR_REF_FROM_RFR;
    pipe.stNrAttr.enCompressMode = COMPRESS_MODE_NONE;
    pipe.stFrameRate.s32SrcFrameRate = -1;
    pipe.stFrameRate.s32DstFrameRate = -1;
    if (vi_call(HI_MPI_VI_CreatePipe(0, &pipe), "create_raw_pipe")) return 1;
    vi_pipe = 1;
    if (vi_call(HI_MPI_VI_StartPipe(0), "start_pipe")) return 1;
    vi_running = 1;
#if !defined(OET_VPSS_PREVIEW) && !defined(OET_H264_PORTRAIT)
    VI_DUMP_ATTR_S dump = {0};
    dump.bEnable = HI_TRUE;
    dump.u32Depth = 2;
    dump.enDumpType = VI_DUMP_TYPE_RAW;
    if (vi_call(HI_MPI_VI_SetPipeDumpAttr(0, &dump), "raw_dump")) return 1;
    vi_dump = 1;
#endif
#ifdef OET_ISP_CAPTURE
    VI_CHN_ATTR_S channel = {0};
    channel.stSize.u32Width = OET_COLOR_WIDTH;
    channel.stSize.u32Height = OET_COLOR_HEIGHT;
#ifdef OET_H264_PORTRAIT
    channel.stSize.u32Width = 1920;
    channel.stSize.u32Height = 1080;
#endif
    channel.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    channel.enDynamicRange = DYNAMIC_RANGE_SDR8;
    channel.enVideoFormat = VIDEO_FORMAT_LINEAR;
    channel.enCompressMode = COMPRESS_MODE_NONE;
    channel.u32Depth = 1;
#ifdef OET_VPSS_PREVIEW
    channel.u32Depth = 0;
#endif
    channel.stFrameRate.s32SrcFrameRate = -1;
    channel.stFrameRate.s32DstFrameRate = -1;
    if (vi_call(HI_MPI_VI_SetChnAttr(0, 0, &channel), "channel_attr_nv21")) return 1;
    if (vi_call(HI_MPI_VI_EnableChn(0, 0), "enable_channel")) return 1;
    vi_channel = 1;
#ifdef OET_H264_PORTRAIT
    if (vi_call(HI_MPI_VI_SetChnRotation(0, 0, ROTATION_90), "channel_rotation_90")) return 1;
    vi_rotated = 1;
#endif
    if (isp_start()) return 1;
#endif
#ifdef OET_VPSS_PREVIEW
    if (preview_vpss_open()) return 1;
#endif
    return 0;
}
#ifdef OET_ISP_CAPTURE
static void vi_isp_attributes(void)
{
    ISP_MODULE_CTRL_U modules = {0};
    HI_S32 rc = HI_MPI_ISP_GetModuleControl(0, &modules);
    printf("OET_ISP_MODULES rc=0x%08x bypass_key=0x%016llx\n", (unsigned)rc,
        (unsigned long long)modules.u64Key);
    ISP_CSC_ATTR_S csc = {0};
    rc = HI_MPI_ISP_GetCSCAttr(0, &csc);
    printf("OET_ISP_CSC rc=0x%08x", (unsigned)rc);
    if (rc == HI_SUCCESS) {
        printf(" enable=%d gamut=%d limited=%d extended=%d ct=%d hue=%u luma=%u contrast=%u saturation=%u matrix=",
            csc.bEnable, csc.enColorGamut, csc.bLimitedRangeEn, csc.bExtCscEn, csc.bCtModeEn,
            csc.u8Hue, csc.u8Luma, csc.u8Contr, csc.u8Satu);
        for (unsigned i=0;i<ISP_CSC_COEF_NUM;i++) printf("%s%d",i?",":"",csc.stCscMagtrx.as16CSCCoef[i]);
        printf(" input_dc=%d,%d,%d output_dc=%d,%d,%d",csc.stCscMagtrx.as16CSCIdc[0],csc.stCscMagtrx.as16CSCIdc[1],csc.stCscMagtrx.as16CSCIdc[2],csc.stCscMagtrx.as16CSCOdc[0],csc.stCscMagtrx.as16CSCOdc[1],csc.stCscMagtrx.as16CSCOdc[2]);
    }
    printf("\n");
    ISP_GAMMA_ATTR_S gamma = {0};
    rc = HI_MPI_ISP_GetGammaAttr(0, &gamma);
    printf("OET_ISP_GAMMA rc=0x%08x", (unsigned)rc);
    if (rc == HI_SUCCESS) {
        printf(" enable=%d curve=%d nodes=%u lut=",gamma.bEnable,gamma.enCurveType,(unsigned)GAMMA_NODE_NUM);
        for (unsigned i=0;i<GAMMA_NODE_NUM;i++) printf("%s%u",i?",":"",gamma.u16Table[i]);
    }
    printf("\n");
    /* Attribute enable is not proof of visible image improvement. Keep each return code. */
    ISP_SHADING_ATTR_S shading = {0};
    rc=HI_MPI_ISP_GetMeshShadingAttr(0,&shading);
    printf("OET_ISP_SHADING rc=0x%08x enable=%d\n",(unsigned)rc,shading.bEnable);
    ISP_DRC_ATTR_S drc = {0};
    rc=HI_MPI_ISP_GetDRCAttr(0,&drc);
    printf("OET_ISP_DRC rc=0x%08x enable=%d\n",(unsigned)rc,drc.bEnable);
    ISP_DEHAZE_ATTR_S dehaze = {0};
    rc=HI_MPI_ISP_GetDehazeAttr(0,&dehaze);
    printf("OET_ISP_DEHAZE rc=0x%08x enable=%d\n",(unsigned)rc,dehaze.bEnable);
    ISP_NR_ATTR_S nr = {0};
    rc=HI_MPI_ISP_GetNRAttr(0,&nr);
    printf("OET_ISP_NR rc=0x%08x enable=%d\n",(unsigned)rc,nr.bEnable);
    ISP_SHARPEN_ATTR_S sharpen = {0};
    rc=HI_MPI_ISP_GetIspSharpenAttr(0,&sharpen);
    printf("OET_ISP_SHARPEN rc=0x%08x enable=%d\n",(unsigned)rc,sharpen.bEnable);
#ifdef OET_ISP_TUNING_DIAGNOSTIC
    if(rc==HI_SUCCESS) {
        printf("OET_ISP_TEXTURE_MODE rc=0x%08x op=%d\n",(unsigned)rc,sharpen.enOpType);
        for(unsigned iso=0;iso<ISP_AUTO_ISO_STRENGTH_NUM;iso++) {
            printf("OET_ISP_TEXTURE_AUTO iso_index=%u overshoot=%u undershoot=%u detail=%u texture=",
                iso,sharpen.stAuto.au8OverShoot[iso],sharpen.stAuto.au8UnderShoot[iso],sharpen.stAuto.au8DetailCtrl[iso]);
            for(unsigned i=0;i<ISP_SHARPEN_GAIN_NUM;i++)printf("%s%u",i?",":"",sharpen.stAuto.au16TextureStr[i][iso]);
            printf(" edge=");
            for(unsigned i=0;i<ISP_SHARPEN_GAIN_NUM;i++)printf("%s%u",i?",":"",sharpen.stAuto.au16EdgeStr[i][iso]);
            printf("\n");
        }
    }
    rc=HI_MPI_ISP_GetNRAttr(0,&nr);
    printf("OET_ISP_NR_TUNING rc=0x%08x",(unsigned)rc);
    if(rc==HI_SUCCESS) {
        printf(" op=%d lsc=%d lsc_max_gain=%u lsc_strength=%u\n",nr.enOpType,nr.bNrLscEnable,nr.u8BnrLscMaxGain,nr.u16BnrLscCmpStrength);
        for(unsigned i=0;i<ISP_AUTO_ISO_STRENGTH_NUM;i++)
            printf("OET_ISP_NR_AUTO iso_index=%u fine=%u coring=%u chroma=%u,%u,%u,%u coarse=%u,%u,%u,%u\n",
                i,nr.stAuto.au8FineStr[i],nr.stAuto.au16CoringWgt[i],
                nr.stAuto.au8ChromaStr[0][i],nr.stAuto.au8ChromaStr[1][i],nr.stAuto.au8ChromaStr[2][i],nr.stAuto.au8ChromaStr[3][i],
                nr.stAuto.au16CoarseStr[0][i],nr.stAuto.au16CoarseStr[1][i],nr.stAuto.au16CoarseStr[2][i],nr.stAuto.au16CoarseStr[3][i]);
    } else printf("\n");
    rc=HI_MPI_ISP_GetMeshShadingAttr(0,&shading);
    printf("OET_ISP_MESH_TUNING rc=0x%08x",(unsigned)rc);
    if(rc==HI_SUCCESS)printf(" enable=%d strength=%u blend=%u",shading.bEnable,shading.u16MeshStr,shading.u16BlendRatio);
    printf("\n");
    ISP_SHADING_LUT_ATTR_S mesh={0};
    rc=HI_MPI_ISP_GetMeshShadingGainLutAttr(0,&mesh);
    printf("OET_ISP_MESH_TABLE rc=0x%08x",(unsigned)rc);
    if(rc==HI_SUCCESS) {
        printf(" scale=%u tables=%u nodes=%u\n",mesh.u8MeshScale,(unsigned)HI_ISP_MLSC_GAIN_LUT_NUM,(unsigned)HI_ISP_LSC_GRID_POINTS);
        for(unsigned t=0;t<HI_ISP_MLSC_GAIN_LUT_NUM;t++) {
            const HI_U16 *channels[]={mesh.astLscGainLut[t].au16RGain,mesh.astLscGainLut[t].au16GrGain,
                mesh.astLscGainLut[t].au16GbGain,mesh.astLscGainLut[t].au16BGain};
            for(unsigned c=0;c<4;c++) {
                printf("OET_ISP_MESH_LUT_%u_%u rc=0x%08x lut=",t,c,(unsigned)rc);
                for(unsigned i=0;i<HI_ISP_LSC_GRID_POINTS;i++)printf("%s%u",i?",":"",channels[c][i]);
                printf("\n");
            }
        }
    } else printf("\n");
#endif
    ISP_LDCI_ATTR_S ldci = {0};
    rc=HI_MPI_ISP_GetLDCIAttr(0,&ldci);
    printf("OET_ISP_LDCI rc=0x%08x enable=%d\n",(unsigned)rc,ldci.bEnable);
}
static int vi_color_measure(const VIDEO_FRAME_INFO_S *frame, unsigned index)
{
#ifdef OET_SDK_AE
    ISP_EXP_INFO_S exposure={0};
    HI_S32 ae_rc=HI_MPI_ISP_QueryExposureInfo(0,&exposure);
    int sensor=open("/dev/i2c-0",O_RDWR|O_CLOEXEC);
    uint8_t exposure_bytes[3]={0};
    int sensor_rc=sensor<0;
    for(unsigned i=0;sensor>=0 && i<3;++i) sensor_rc|=read_id(sensor,0x3e00+i,&exposure_bytes[i]);
    uint8_t gain_bytes[4]={0};
    int gain_rc=sensor<0;
    for(unsigned i=0;sensor>=0 && i<4;++i) gain_rc|=read_id(sensor,0x3e06+i,&gain_bytes[i]);
    if(sensor>=0) close(sensor);
    printf("OET_QUERY_AE index=%u rc=0x%08x requested_lines=%u sensor_rc=%d sensor_lines=%u\n",
        index,(unsigned)ae_rc,sc2310_ae_lines,sensor_rc,
        ((exposure_bytes[0]&15)*4096u+exposure_bytes[1]*16u+(exposure_bytes[2]>>4))/2);
    /* Sequential I2C observation, not a frame-atomic snapshot of SDK statistics. */
    printf("OET_SENSOR_GAIN index=%u rc=%d requested_q10=%u regs_3e06_3e09=%02x,%02x,%02x,%02x\n",
        index,gain_rc,(unsigned)sc2310_ae_again64*16,
        gain_bytes[0],gain_bytes[1],gain_bytes[2],gain_bytes[3]);
    if(ae_rc==HI_SUCCESS) printf("OET_EXPOSURE_INFO time=%u again=%u dgain=%u isp_gain=%u iso=%u luma=%u max=%u hist_error=%d\n",
        exposure.u32ExpTime,exposure.u32AGain,exposure.u32DGain,exposure.u32ISPDGain,
        exposure.u32ISO,exposure.u8AveLum,exposure.bExposureIsMAX,exposure.s16HistError);
#endif
    if (index==32) vi_isp_attributes();
    ISP_WB_INFO_S wb = {0};
    HI_S32 rc = HI_MPI_ISP_QueryWBInfo(0, &wb);
    printf("OET_QUERY_WB index=%u rc=0x%08x", index, (unsigned)rc);
    if (rc == HI_SUCCESS) {
        printf(" gains=%u,%u,%u,%u saturation=%u temp=%u ccm=",
            wb.u16Rgain, wb.u16Grgain, wb.u16Gbgain, wb.u16Bgain, wb.u16Saturation, wb.u16ColorTemp);
        for (unsigned i = 0; i < 9; ++i) printf("%s%04x", i ? "," : "", wb.au16CCM[i]);
    }
    printf("\n"); /* Query failure remains evidence; do not fabricate fixed-callback readback. */
    ISP_INNER_STATE_INFO_S inner = {0};
    rc = HI_MPI_ISP_QueryInnerStateInfo(0, &inner);
    printf("OET_QUERY_INNER index=%u rc=0x%08x", index, (unsigned)rc);
    if (rc == HI_SUCCESS)
        printf(" drc=%u dehaze=%u nr_fine=%u nr_coring=%u nr_coarse=%u,%u,%u,%u black=%u,%u,%u,%u",
            inner.u16DrcStrengthActual, inner.u16DeHazeStrengthActual,
            inner.u8FineStr, inner.u16CoringWgt,
            inner.au16CoarseStr[0], inner.au16CoarseStr[1], inner.au16CoarseStr[2], inner.au16CoarseStr[3],
            inner.au16BLActual[0], inner.au16BLActual[1], inner.au16BLActual[2], inner.au16BLActual[3]);
    printf("\n");
    size_t stride = frame->stVFrame.u32Stride[1];
    size_t bytes = stride * (OET_COLOR_HEIGHT / 2);
    uint64_t address = frame->stVFrame.u64PhyAddr[1];
    if (stride < OET_COLOR_WIDTH || stride > 4096 || address < 0x90000000ULL ||
        address > 0x94000000ULL - bytes) return 1;
    unsigned char *data = HI_MPI_SYS_Mmap(address, bytes);
    if (!data) return 1;
    double u = 0, v = 0;
    int failed = nv21_patch(data, stride, OET_COLOR_WIDTH, OET_COLOR_HEIGHT, &u, &v);
    failed |= vi_call(HI_MPI_SYS_Munmap(data, bytes), "unmap_chroma_patch");
    if (!failed) printf("OET_CHROMA_PATCH index=%u x=%u y=%u size=64x64 U=%.3f V=%.3f reference=operator_required\n",
        index, ((OET_COLOR_WIDTH-64)/2)&~1u, ((OET_COLOR_HEIGHT-64)/2)&~1u, u, v);
    return failed;
}
#ifdef OET_ISP_TUNING_DIAGNOSTIC
/* Processed luma, not RAW sensor noise. Keep the exact pixels for host analysis. */
static int vi_noise_patch(const VIDEO_FRAME_INFO_S *frame, unsigned index)
{
    if(index<32 || index>=48)return 0;
    size_t stride=frame->stVFrame.u32Stride[0],bytes=stride*OET_COLOR_HEIGHT;
    uint64_t address=frame->stVFrame.u64PhyAddr[0];
    if(stride<OET_COLOR_WIDTH || stride>4096 || address<0x90000000ULL || address>0x94000000ULL-bytes)return 1;
    ISP_EXP_INFO_S exposure={0};
    if(vi_call(HI_MPI_ISP_QueryExposureInfo(0,&exposure),"noise_exposure"))return 1;
    unsigned char *data=HI_MPI_SYS_Mmap(address,bytes);
    if(!data)return 1;
    unsigned x=(OET_COLOR_WIDTH-64)/2,y=(OET_COLOR_HEIGHT-64)/2;
    printf("OET_NOISE_PATCH index=%u pts=%llu exposure_us=%u again=%u dgain=%u isp_gain=%u y=",
        index,(unsigned long long)frame->stVFrame.u64PTS,exposure.u32ExpTime,exposure.u32AGain,exposure.u32DGain,exposure.u32ISPDGain);
    for(unsigned row=0;row<64;row++)for(unsigned col=0;col<64;col++)printf("%02x",data[(y+row)*stride+x+col]);
    printf("\n");
    return vi_call(HI_MPI_SYS_Munmap(data,bytes),"unmap_noise_patch");
}
#endif
static int vi_color_capture(void)
{
    VIDEO_FRAME_INFO_S f = {0};
#ifdef OET_ISP_SHARPEN_PERCENT
    unsigned sharpen_percent=OET_ISP_SHARPEN_PERCENT;
#else
    unsigned sharpen_percent=camera_settings.sharpen_percent;
#endif
    ISP_SHARPEN_ATTR_S trial_sharpen={0};
    if(vi_call(HI_MPI_ISP_GetIspSharpenAttr(0,&trial_sharpen),"trial_sharpen_get"))return 1;
    trial_sharpen.bEnable=sharpen_percent!=0;
    for(unsigned i=0;i<ISP_SHARPEN_GAIN_NUM;i++) {
        trial_sharpen.stManual.au16TextureStr[i]=trial_sharpen.stManual.au16TextureStr[i]*sharpen_percent/100;
        trial_sharpen.stManual.au16EdgeStr[i]=trial_sharpen.stManual.au16EdgeStr[i]*sharpen_percent/100;
        for(unsigned iso=0;iso<ISP_AUTO_ISO_STRENGTH_NUM;iso++) {
            trial_sharpen.stAuto.au16TextureStr[i][iso]=trial_sharpen.stAuto.au16TextureStr[i][iso]*sharpen_percent/100;
            trial_sharpen.stAuto.au16EdgeStr[i][iso]=trial_sharpen.stAuto.au16EdgeStr[i][iso]*sharpen_percent/100;
        }
    }
    trial_sharpen.stManual.u8OverShoot=trial_sharpen.stManual.u8OverShoot*sharpen_percent/100;
    trial_sharpen.stManual.u8UnderShoot=trial_sharpen.stManual.u8UnderShoot*sharpen_percent/100;
    for(unsigned iso=0;iso<ISP_AUTO_ISO_STRENGTH_NUM;iso++) {
        trial_sharpen.stAuto.au8OverShoot[iso]=trial_sharpen.stAuto.au8OverShoot[iso]*sharpen_percent/100;
        trial_sharpen.stAuto.au8UnderShoot[iso]=trial_sharpen.stAuto.au8UnderShoot[iso]*sharpen_percent/100;
    }
    ISP_SHARPEN_ATTR_S desired_sharpen=trial_sharpen;
    if(vi_call(HI_MPI_ISP_SetIspSharpenAttr(0,&trial_sharpen),"trial_sharpen_set") ||
       vi_call(HI_MPI_ISP_GetIspSharpenAttr(0,&trial_sharpen),"trial_sharpen_readback") ||
       trial_sharpen.bEnable!=desired_sharpen.bEnable || memcmp(&trial_sharpen.stAuto,&desired_sharpen.stAuto,sizeof(trial_sharpen.stAuto)) ||
       memcmp(&trial_sharpen.stManual,&desired_sharpen.stManual,sizeof(trial_sharpen.stManual)))return 1;
    printf("OET_CAMERA_SHARPEN_READBACK percent=%u readback=OK\n",sharpen_percent);
    ISP_MODULE_CTRL_U controls = {0};
    if (vi_call(HI_MPI_ISP_GetModuleControl(0, &controls), "get_isp_module_controls")) return 1;
    printf("OET_ISP_COLOR_CONTROLS phase=start wb_bypass=%u ccm_bypass=%u gamma_bypass=%u csc_bypass=%u awbstat_bypass=%u\n",
        (unsigned)controls.bitBypassWBGain, (unsigned)controls.bitBypassColorMatrix,
        (unsigned)controls.bitBypassGamma, (unsigned)controls.bitBypassCsConv,
        (unsigned)controls.bitBypassAWBStat);
    uint64_t first = 0, last = 0;
    unsigned count = 100;
#ifdef OET_H264_CAPTURE
    if (venc_open()) return 1;
#endif
    if (preview_live) count = UINT32_MAX;
#if defined(OET_JPEG_CAPTURE) && defined(OET_FB_PREVIEW)
    struct oet_shot_clock shot_clock = {0,0,capture_shots};
    preview_guest_controls = capture_timed;
    preview_print_shots = capture_shots;
    if (capture_timed) count = 1000; /* Frame bound in addition to existing alarm. */
#endif
#ifdef OET_FB_PREVIEW
    if (preview_open()) return 1;
#endif
    struct timespec wall_start, wall_end, cpu_start, cpu_end;
    clock_gettime(CLOCK_MONOTONIC, &wall_start);
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &cpu_start);
    for (unsigned index = 0; index < count; ++index) {
        if (stopped) {
#ifdef OET_H264_CAPTURE
            if (preview_live) return index ? venc_publish(index) : 1;
#endif
            return preview_live ? 0 : 1;
        }
        int failed = 0;
#ifdef OET_SDK_AE
        /* Poll at about 4 Hz, without an ISP transaction when the point is unchanged. */
        if(index%6==0 && isp_metering_refresh(0))return 1;
#endif
#ifdef OET_VPSS_PREVIEW
        HI_S32 acquired = HI_MPI_VPSS_GetChnFrame(0, 0, &f, 1200);
#else
        HI_S32 acquired = HI_MPI_VI_GetChnFrame(0, 0, &f, 1200);
#endif
        if (acquired != HI_SUCCESS) {
            if (stopped && preview_live) {
                printf("OET_CAPTURE_STOP_DURING_WAIT rc=0x%08x completed=%u\n",(unsigned)acquired,index);
#ifdef OET_H264_CAPTURE
                return index ? venc_publish(index) : 1;
#else
                return 0;
#endif
            }
            vi_call(acquired,"get_color_frame");return 1;
        }
        if (!preview_live || index%(getenv("OET_AUDIO_SHARED_POOL") ? 25 : 300)==0) printf("OET_COLOR_FRAME index=%u width=%u height=%u stride=%u,%u format=%d pts=%llu\n",
            index, f.stVFrame.u32Width, f.stVFrame.u32Height,
            f.stVFrame.u32Stride[0], f.stVFrame.u32Stride[1],
            f.stVFrame.enPixelFormat, (unsigned long long)f.stVFrame.u64PTS);
        if (index == 0) first = f.stVFrame.u64PTS;
        else if (f.stVFrame.u64PTS <= last) failed = 1;
        last = f.stVFrame.u64PTS;
#if defined(OET_JPEG_CAPTURE) && defined(OET_FB_PREVIEW)
        if (capture_timed) {
            if (!index) shot_clock.deadline = last + 3000000;
            preview_countdown_ms = oet_shot_remaining(&shot_clock, last);
        }
#endif
        if (f.stVFrame.u32Width != OET_COLOR_WIDTH || f.stVFrame.u32Height != OET_COLOR_HEIGHT ||
            f.stVFrame.enPixelFormat != PIXEL_FORMAT_YVU_SEMIPLANAR_420 ||
            f.stVFrame.enCompressMode != COMPRESS_MODE_NONE) failed = 1;
#ifdef OET_VPSS_PREVIEW
        if (!failed) failed = preview_vpss_draw(&f);
#elif defined(OET_FB_PREVIEW)
        if (!failed) failed = preview_draw(&f);
#endif
#if defined(OET_FB_PREVIEW) && !defined(OET_PREVIEW_NO_RENDER)
        if (!failed && preview_live && index == 0) {
            printf("OET_WELCOME_VIDEO_READY monotonic_seconds=%.6f\n", preview_now());
            fflush(stdout);
        }
#endif
#ifdef OET_H264_CAPTURE
        if (!failed) failed = venc_frame(&f);
#endif
        const char *capture_path = index == count - 1 ? "frame.nv21" : NULL;
#ifdef OET_JPEG_CAPTURE
        const char *shot_paths[] = {"shot1.nv21", "shot2.nv21", "shot3.nv21", "frame.nv21"};
        for (unsigned shot = 0; shot < 4; ++shot)
            if (!capture_timed && capture_shots == 4 && index == (shot + 1) * count / 4 - 1) {
                capture_path = shot_paths[shot];
                printf("OET_SHEET_SHOT number=%u index=%u pts=%llu path=%s\n", shot + 1, index,
                    (unsigned long long)f.stVFrame.u64PTS, capture_path);
            }
#endif
#if defined(OET_JPEG_CAPTURE) && defined(OET_FB_PREVIEW)
        if (capture_timed) {
            capture_path = NULL;
            if (!failed && oet_shot_due(&shot_clock, last)) {
                capture_path = capture_shots == 4 ? shot_paths[shot_clock.taken-1] : "frame.nv21";
                printf("OET_TIMED_SHOT number=%u pts=%llu index=%u\n", shot_clock.taken,
                    (unsigned long long)last, index);
                preview_shutter();
            }
        }
#endif
        if (preview_live) capture_path = NULL;
#ifdef OET_ISP_TUNING_DIAGNOSTIC
        if(!failed)failed=vi_noise_patch(&f,index);
#endif
        /* Timed sessions stop before count-1: observe after startup and on
         * actual shots while this frame is still owned, including the last. */
        if (!failed && (index == 0 || index == 32 || capture_path || index == count - 1))
            failed = vi_color_measure(&f, index);
        if (!failed && capture_path) {
            int output = open(capture_path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
            if (output < 0) failed = 1;
            for (unsigned plane = 0; output >= 0 && plane < 2 && !failed; ++plane) {
                size_t stride = f.stVFrame.u32Stride[plane];
                unsigned rows = plane ? OET_COLOR_HEIGHT / 2 : OET_COLOR_HEIGHT;
                size_t bytes = stride * rows;
                uint64_t address = f.stVFrame.u64PhyAddr[plane];
                if (stride < OET_COLOR_WIDTH || stride > 4096 || address < 0x90000000ULL ||
                    address > 0x94000000ULL - bytes) { failed = 1; break; }
                unsigned char *data = HI_MPI_SYS_Mmap(address, bytes);
                if (!data) { failed = 1; break; }
                for (unsigned row = 0; row < rows && !failed; ++row) {
                    size_t sent = 0;
                    while (sent < OET_COLOR_WIDTH) {
                        ssize_t n = write(output, data + row * stride + sent, OET_COLOR_WIDTH - sent);
                        if (n <= 0) { failed = 1; break; }
                        sent += (size_t)n;
                    }
                }
                failed |= vi_call(HI_MPI_SYS_Munmap(data, bytes), "unmap_color");
            }
            if (output >= 0 && close(output)) failed = 1;
            if (failed) unlink(capture_path);
            else printf("OET_COLOR_SAVED nv21=%dx%d bytes=%d\n", OET_COLOR_WIDTH, OET_COLOR_HEIGHT,
                OET_COLOR_WIDTH * OET_COLOR_HEIGHT * 3 / 2);
        }
#ifdef OET_VPSS_PREVIEW
        failed |= vi_call(HI_MPI_VPSS_ReleaseChnFrame(0, 0, &f), "release_vpss_full");
#else
        failed |= vi_call(HI_MPI_VI_ReleaseChnFrame(0, 0, &f), "release_color");
#endif
        if (failed) return 1;
#if defined(OET_JPEG_CAPTURE) && defined(OET_FB_PREVIEW)
        if (capture_timed && shot_clock.taken == shot_clock.total) { count = index+1; break; }
#endif
    }
#if defined(OET_JPEG_CAPTURE) && defined(OET_FB_PREVIEW)
    if (capture_timed && shot_clock.taken != shot_clock.total) return 1;
#endif
#ifdef OET_H264_CAPTURE
    if (venc_publish(count)) return 1;
#endif
    clock_gettime(CLOCK_MONOTONIC, &wall_end);
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &cpu_end);
    double wall = wall_end.tv_sec - wall_start.tv_sec + (wall_end.tv_nsec-wall_start.tv_nsec)/1e9;
    double cpu = cpu_end.tv_sec - cpu_start.tv_sec + (cpu_end.tv_nsec-cpu_start.tv_nsec)/1e9;
    printf("OET_COLOR_CADENCE frames=%u pts_delta_us=%llu fps=%.3f wall_s=%.3f process_cpu_s=%.3f cpu_percent=%.1f\n",
        count, (unsigned long long)(last-first), (count-1)*1000000.0/(double)(last-first),wall,cpu,100*cpu/wall);
#ifdef OET_JPEG_CAPTURE
    if (vi_call(HI_MPI_ISP_GetModuleControl(0, &controls), "get_isp_module_controls_end")) return 1;
    printf("OET_ISP_COLOR_CONTROLS phase=end wb_bypass=%u ccm_bypass=%u gamma_bypass=%u csc_bypass=%u awbstat_bypass=%u\n",
        (unsigned)controls.bitBypassWBGain, (unsigned)controls.bitBypassColorMatrix,
        (unsigned)controls.bitBypassGamma, (unsigned)controls.bitBypassCsConv,
        (unsigned)controls.bitBypassAWBStat);
    clock_gettime(CLOCK_MONOTONIC, &wall_start);
    const int jpeg_portrait = capture_portrait;
    const unsigned jpeg_count = capture_shots;
    const char *jpeg_inputs[] = {"shot1.nv21", "shot2.nv21", "shot3.nv21", "frame.nv21"};
    if (stopped) return 1;
    if (jpeg_count == 4) {
        if (oet_jpeg_nv21_frames(jpeg_inputs, 4, "frame.jpg", 1)) return 1;
    } else if (oet_jpeg_nv21("frame.nv21", "frame.jpg", jpeg_portrait)) return 1;
    clock_gettime(CLOCK_MONOTONIC, &wall_end);
    wall = wall_end.tv_sec - wall_start.tv_sec + (wall_end.tv_nsec-wall_start.tv_nsec)/1e9;
    struct stat jpeg_stat;
    if (stat("frame.jpg", &jpeg_stat)) return 1;
    printf("OET_JPEG_SAVED width=%u height=%u bytes=%lld seconds=%.3f\n",
        jpeg_portrait || jpeg_count == 4 ? (unsigned)OET_PRINT_W : 1920u,
        jpeg_portrait || jpeg_count == 4 ? (unsigned)OET_PRINT_H : 1080u,
        (long long)jpeg_stat.st_size, wall);
#ifdef OET_FB_PREVIEW
    preview_hold_frame = capture_timed && getenv("OET_CAPTURE_HOLD_FRAME");
#endif
#endif
    return 0;
}
#endif
static int vi_capture(void)
{
#if defined(OET_VPSS_PREVIEW) || defined(OET_H264_PORTRAIT)
    puts("OET_VI_RAW_SKIPPED_ONLINE");
    return vi_color_capture();
#else
    VIDEO_FRAME_INFO_S frame = {0};
    int result = 1, fd;
    void *pixels;
    size_t bytes, offset = 0;
    if (vi_call(HI_MPI_VI_GetPipeFrame(0, &frame, 1200), "get_raw_frame")) return 1;
    printf("OET_VI_FRAME width=%u height=%u stride=%u format=%d compression=%d phys=0x%llx pts=%llu\n",
        frame.stVFrame.u32Width, frame.stVFrame.u32Height, frame.stVFrame.u32Stride[0],
        frame.stVFrame.enPixelFormat, frame.stVFrame.enCompressMode,
        (unsigned long long)frame.stVFrame.u64PhyAddr[0], (unsigned long long)frame.stVFrame.u64PTS);
    if (frame.stVFrame.u32Width != 1920 || frame.stVFrame.u32Height != 1080 ||
        frame.stVFrame.enPixelFormat != PIXEL_FORMAT_RGB_BAYER_12BPP ||
        frame.stVFrame.enCompressMode != COMPRESS_MODE_NONE ||
        frame.stVFrame.u32Stride[0] < 2880 || frame.stVFrame.u32Stride[0] > 4096) goto release;
    bytes = (size_t)frame.stVFrame.u32Stride[0] * 1080;
    if (frame.stVFrame.u64PhyAddr[0] < 0x90000000ULL ||
        frame.stVFrame.u64PhyAddr[0] > 0x94000000ULL - bytes) goto release;
    pixels = HI_MPI_SYS_Mmap(frame.stVFrame.u64PhyAddr[0], bytes);
    if (!pixels) goto release;
    fd = open("frame.raw", O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd >= 0) {
        while (offset < bytes) {
            ssize_t written = write(fd, (char *)pixels + offset, bytes - offset);
            if (written <= 0) break;
            offset += (size_t)written;
        }
        if (close(fd) == 0 && offset == bytes) {
            printf("OET_VI_RAW_SAVED bytes=%zu\n", bytes);
            result = 0;
        } else unlink("frame.raw");
    }
    if (vi_call(HI_MPI_SYS_Munmap(pixels, bytes), "unmap")) result = 1;
release:
    if (vi_call(HI_MPI_VI_ReleasePipeFrame(0, &frame), "release_frame")) result = 1;
#ifdef OET_ISP_CAPTURE
    if (!result) {
        VI_DUMP_ATTR_S dump = {0};
        result = vi_call(HI_MPI_VI_SetPipeDumpAttr(0, &dump), "raw_dump_off_before_color");
        if (!result) {
            vi_dump = 0;
            result = vi_color_capture();
        }
    }
#endif
    return result;
#endif
}
