/* The caller owns SC2310 programming and stream-off. Default bring-up has no
 * callback sensor writes; OET_SDK_AE qualifies frame-sync on known I2C0 only.
 * SDK defaults alone are not calibrated SC2310 color/AE/AWB tuning. */
#include <pthread.h>
#include <math.h>
#include "mpi_isp.h"
#include "mpi_awb.h"
#include "hi_comm_sns.h"
#ifdef OET_SDK_AE
#include "mpi_ae.h"
#include "sc2310_ae.h"
#include "../oet-preview/oet_metering.h"
static struct oet_metering_point isp_metering_point={-1,-1};
static int isp_metering_refresh(int force)
{
    struct oet_metering_point point={-1,-1};
    if(camera_settings.ae_auto)oet_metering_read(&point);
    if(!force && point.x==isp_metering_point.x && point.y==isp_metering_point.y)return 0;
    ISP_STATISTICS_CFG_S desired={0}, actual={0};
    if(vi_call(HI_MPI_ISP_GetStatisticsConfig(0,&desired),"ae_metering_get"))return 1;
    if(point.x<0)sc2310_ae_center_weights(&desired.stAECfg);
    else sc2310_ae_point_weights(&desired.stAECfg,point.x,point.y);
    if(vi_call(HI_MPI_ISP_SetStatisticsConfig(0,&desired),"ae_metering_set") ||
       vi_call(HI_MPI_ISP_GetStatisticsConfig(0,&actual),"ae_metering_readback"))return 1;
    if(memcmp(desired.stAECfg.au8Weight,actual.stAECfg.au8Weight,sizeof(desired.stAECfg.au8Weight)))return 1;
    isp_metering_point=point;
    printf("OET_AE_METERING_READBACK mode=%s x=%d y=%d rows=%u cols=%u center=%u edge=1\n",
        point.x<0?"center":"point",point.x,point.y,AE_ZONE_ROW,AE_ZONE_COLUMN,OET_AE_CENTER_WEIGHT);
    fflush(stdout);return 0;
}
#endif
#include "sc2310_ccm.h"
#ifdef OET_SDK_AWB
#include "sc2310_awb_defaults.h"
#endif
#ifndef OET_CCM_TEMP
#define OET_CCM_TEMP 4669
#endif
static int isp_registered, isp_memory, isp_thread_started;
static pthread_t isp_thread;
static int isp_ae_registered, isp_awb_registered;
#ifdef OET_SDK_AE
static ALG_LIB_S fixed_ae = {.s32Id = 0, .acLibName = "hisi_ae_lib"};
static int isp_ae_sensor_registered;
#else
static ALG_LIB_S fixed_ae = {.s32Id = 0, .acLibName = "oet_fixed_ae"};
#endif
#ifdef OET_SDK_AWB
static ALG_LIB_S fixed_awb = {.s32Id = 0, .acLibName = "hisi_awb_lib"};
static int isp_awb_sensor_registered;
static HI_S32 sdk_awb_defaults(VI_PIPE pipe, AWB_SENSOR_DEFAULT_S *defaults)
{
    if (pipe != 0 || !defaults) return HI_FAILURE;
    *defaults = vendor_awb_defaults;
    puts("OET_SDK_AWB_DEFAULTS ref=4950 ccm_entries=4 source=vendor_sc2310");
    return HI_SUCCESS;
}
#else
static ALG_LIB_S fixed_awb = {.s32Id = 0, .acLibName = "oet_fixed_awb"};
#endif
#if !defined(OET_SDK_AE) || !defined(OET_SDK_AWB)
static HI_S32 fixed_exit(HI_S32 id) { (void)id; return HI_SUCCESS; }
#endif
#ifndef OET_SDK_AWB
static HI_S32 fixed_ctrl(HI_S32 id, HI_U32 command, HI_VOID *value)
{
    (void)id; (void)command; (void)value;
    return HI_SUCCESS;
}
#endif
#ifndef OET_SDK_AE
static HI_S32 fixed_ae_ctrl(HI_S32 id, HI_U32 command, HI_VOID *value)
{
    (void)id;
    if (command == ISP_AE_INIT_INFO_GET && value) {
        ISP_AE_INIT_INFO_S *initial = value;
        initial->u32IspDgain = 256;
        initial->u32Iso = 100;
    }
    return HI_SUCCESS;
}
static HI_S32 fixed_ae_init(HI_S32 id, const ISP_AE_PARAM_S *param)
{
    (void)id; (void)param;
    return HI_SUCCESS;
}
static HI_S32 fixed_ae_run(HI_S32 id, const ISP_AE_INFO_S *info, ISP_AE_RESULT_S *r, HI_S32 reserved)
{
    (void)id; (void)info; (void)reserved;
    memset(r, 0, sizeof(*r));
    r->u32IspDgain = 256; /* SDK Q8 unity */
    r->u32Again = r->u32Dgain = 1024;
    r->u32Iso = 100;
    r->u8AERunInterval = 1;
    for (unsigned i = 0; i < AE_INT_TIME_NUM; ++i) r->u32IntTime[i] = 1;
    for (unsigned i = 0; i < WDR_MAX_FRAME_NUM; ++i) r->au32WDRGain[i] = 256;
    /* Diagnostic metadata only: sensor register callback remains empty. */
    return HI_SUCCESS;
}
#endif
#ifndef OET_SDK_AWB
static HI_S32 fixed_awb_run(HI_S32 id, const ISP_AWB_INFO_S *info, ISP_AWB_RESULT_S *r, HI_S32 reserved)
{
    (void)id; (void)info; (void)reserved;
    static unsigned observed;
    if (info && info->pstAwbStat1 && observed < 8 && (info->u32FrameCnt % 8 == 0)) {
        const ISP_AWB_STAT_1_S *s = info->pstAwbStat1;
        printf("OET_AWB_STATS frame=%u rgb=%u,%u,%u count=%u gain_switch=%u stat_switch=%u sensor_gain=%d\n",
            info->u32FrameCnt, s->u16MeteringAwbAvgR, s->u16MeteringAwbAvgG,
            s->u16MeteringAwbAvgB, s->u16MeteringAwbCountAll,
            info->u8AwbGainSwitch, info->u8AwbStatSwitch, info->bWbGainInSensor);
        ++observed;
    }
    memset(r, 0, sizeof(*r));
    /* TIB-022: extracted lens/board StaticWB, Q8 to callback Q16. */
    r->au32WhiteBalanceGain[0] = 0x188u << 8;
    r->au32WhiteBalanceGain[1] = r->au32WhiteBalanceGain[2] = 0x100u << 8;
    r->au32WhiteBalanceGain[3] = 0x213u << 8;
#ifdef OET_AWB_GRAYWORLD
    /* One scene-dependent gray-world estimate, frozen for this RAM trial.
     * This is neither sensor calibration nor a converged automatic AWB loop. */
    static unsigned red_gain = 65536, blue_gain = 65536;
    static int estimated;
    if (!estimated && info && info->u32FrameCnt >= 16 && info->pstAwbStat1) {
        const ISP_AWB_STAT_1_S *s = info->pstAwbStat1;
        if (s->u16MeteringAwbCountAll && s->u16MeteringAwbAvgR >= 256 &&
            s->u16MeteringAwbAvgG >= 256 && s->u16MeteringAwbAvgB >= 256) {
            uint64_t green_q16 = (uint64_t)s->u16MeteringAwbAvgG * 65536;
            red_gain = green_q16 / s->u16MeteringAwbAvgR;
            blue_gain = green_q16 / s->u16MeteringAwbAvgB;
            if (red_gain < 32768) red_gain = 32768;
            if (red_gain > 131072) red_gain = 131072;
            if (blue_gain < 32768) blue_gain = 32768;
            if (blue_gain > 131072) blue_gain = 131072;
            estimated = 1;
            printf("OET_AWB_GRAYWORLD_FROZEN frame=%u gains_q16=%u,65536,65536,%u\n",
                info->u32FrameCnt, red_gain, blue_gain);
        }
    }
    r->au32WhiteBalanceGain[0] = red_gain;
    r->au32WhiteBalanceGain[3] = blue_gain;
#endif
#ifdef OET_AWB_RESPONSE_TEST
    /* Diagnostic step only, deliberately not a color calibration. Four-shot
     * capture spans this change so downstream pixel response is observable. */
    unsigned phase = info && info->u32FrameCnt >= 64;
    r->au32WhiteBalanceGain[0] = r->au32WhiteBalanceGain[3] = phase ? 131072 : 65536;
    static int logged_phase = -1;
    if (info && (int)phase != logged_phase) {
        printf("OET_AWB_RESPONSE_STEP frame=%u phase=%u rb_gain_q16=%u\n",
            info->u32FrameCnt, phase, r->au32WhiteBalanceGain[0]);
        logged_phase = (int)phase;
    }
#endif
    r->u32ColorTemp = sc2310_ccm(OET_CCM_TEMP, r->au16ColorMatrix);
    r->u8Saturation = 108;
    /* Fixed manual reference, not measured temperature or automatic AWB. */
    return HI_SUCCESS;
}
static HI_S32 fixed_awb_init(HI_S32 id, const ISP_AWB_PARAM_S *param, ISP_AWB_RESULT_S *r)
{
    if (param) printf("OET_AWB_INIT zones=%u,%u bins=%u size=%u,%u\n",
        param->u8AWBZoneRow, param->u8AWBZoneCol, param->u8AWBZoneBin,
        param->u16AWBWidth, param->u16AWBHeight);
    return fixed_awb_run(id, NULL, r, 0);
}
#endif
static void isp_sensor_owned_by_caller(VI_PIPE pipe) { (void)pipe; }
static void isp_no_pixel_calibration(VI_PIPE pipe, HI_BOOL enable)
{
    (void)pipe;
    (void)enable;
}
static HI_S32 isp_black_level(VI_PIPE pipe, ISP_CMOS_BLACK_LEVEL_S *black)
{
    (void)pipe;
    memset(black, 0, sizeof(*black));
    for (unsigned i = 0; i < ISP_BAYER_CHN_NUM; ++i) black->au16BlackLevel[i] = 240;
    return HI_SUCCESS;
}
static HI_S32 isp_defaults(VI_PIPE pipe, ISP_CMOS_DEFAULT_S *d)
{
    (void)pipe;
    memset(d, 0, sizeof(*d));
    d->stSensorMode.u32SensorID = 2310;
    return HI_SUCCESS;
}
static HI_S32 isp_registers(VI_PIPE pipe, ISP_SNS_REGS_INFO_S *r)
{
#ifdef OET_SDK_AE
    return sc2310_ae_registers(pipe,r);
#else
    (void)pipe;
    memset(r, 0, sizeof(*r));
    r->enSnsType = ISP_SNS_I2C_TYPE;
    r->unComBus.s8I2cDev = -1;
    r->bConfig = HI_TRUE;
    return HI_SUCCESS;
#endif
}
static HI_S32 isp_image_mode(VI_PIPE pipe, ISP_CMOS_SENSOR_IMAGE_MODE_S *m)
{
    (void)pipe;
    return m->u16Width == 1920 && m->u16Height == 1080 &&
        m->f32Fps == 25.0f && m->u8SnsMode == 0 ? HI_SUCCESS : HI_FAILURE;
}
static HI_S32 isp_wdr_mode(VI_PIPE pipe, HI_U8 mode)
{
    (void)pipe;
    return mode == WDR_MODE_NONE ? HI_SUCCESS : HI_FAILURE;
}
static void *isp_run_thread(void *unused)
{
    (void)unused;
    vi_call(HI_MPI_ISP_Run(0), "isp_run_returned");
    return NULL;
}
static int isp_start(void)
{
    ISP_SNS_ATTR_INFO_S attr = {.eSensorId = 2310};
    ISP_SENSOR_REGISTER_S callbacks = {0};
    ISP_PUB_ATTR_S pub = {0};
    callbacks.stSnsExp.pfn_cmos_sensor_init = isp_sensor_owned_by_caller;
    callbacks.stSnsExp.pfn_cmos_sensor_exit = isp_sensor_owned_by_caller;
    callbacks.stSnsExp.pfn_cmos_set_pixel_detect = isp_no_pixel_calibration;
    callbacks.stSnsExp.pfn_cmos_get_isp_black_level = isp_black_level;
    callbacks.stSnsExp.pfn_cmos_get_isp_default = isp_defaults;
    callbacks.stSnsExp.pfn_cmos_get_sns_reg_info = isp_registers;
    callbacks.stSnsExp.pfn_cmos_set_image_mode = isp_image_mode;
    callbacks.stSnsExp.pfn_cmos_set_wdr_mode = isp_wdr_mode;
    if (vi_call(HI_MPI_ISP_SensorRegCallBack(0, &attr, &callbacks), "isp_register_sensor")) return 1;
    isp_registered = 1;
#ifndef OET_SDK_AE
    ISP_AE_REGISTER_S ae = {.stAeExpFunc = {
        .pfn_ae_init = fixed_ae_init, .pfn_ae_run = fixed_ae_run,
        .pfn_ae_ctrl = fixed_ae_ctrl, .pfn_ae_exit = fixed_exit}};
#endif
#ifndef OET_SDK_AWB
    ISP_AWB_REGISTER_S awb = {.stAwbExpFunc = {
        .pfn_awb_init = fixed_awb_init, .pfn_awb_run = fixed_awb_run,
        .pfn_awb_ctrl = fixed_ctrl, .pfn_awb_exit = fixed_exit}};
#endif
#ifdef OET_SDK_AE
    if (vi_call(HI_MPI_AE_Register(0,&fixed_ae),"register_sdk_ae")) return 1;
    isp_ae_registered=1;
    AE_SENSOR_REGISTER_S ae={.stSnsExp={
        .pfn_cmos_get_ae_default=sc2310_ae_default,
        .pfn_cmos_fps_set=sc2310_ae_fps,.pfn_cmos_slow_framerate_set=sc2310_ae_slow,
        .pfn_cmos_inttime_update=sc2310_ae_exposure,.pfn_cmos_gains_update=sc2310_ae_gains,
        .pfn_cmos_again_calc_table=sc2310_ae_again_table,.pfn_cmos_dgain_calc_table=sc2310_ae_gain_table}};
    if (vi_call(HI_MPI_AE_SensorRegCallBack(0,&fixed_ae,&attr,&ae),"register_sdk_ae_sensor")) return 1;
    isp_ae_sensor_registered=1;
#else
    if (vi_call(HI_MPI_ISP_AELibRegCallBack(0, &fixed_ae, &ae), "register_fixed_ae")) return 1;
#endif
    isp_ae_registered = 1;
#ifdef OET_SDK_AWB
    if (vi_call(HI_MPI_AWB_Register(0, &fixed_awb), "register_sdk_awb")) return 1;
    isp_awb_registered = 1;
    AWB_SENSOR_REGISTER_S awb = {.stSnsExp.pfn_cmos_get_awb_default = sdk_awb_defaults};
    if (vi_call(HI_MPI_AWB_SensorRegCallBack(0, &fixed_awb, &attr, &awb), "register_sdk_awb_sensor")) return 1;
    isp_awb_sensor_registered = 1;
#else
    if (vi_call(HI_MPI_ISP_AWBLibRegCallBack(0, &fixed_awb, &awb), "register_fixed_awb")) return 1;
#endif
    isp_awb_registered = 1;
    if (vi_call(HI_MPI_ISP_MemInit(0), "isp_mem_init")) return 1;
    isp_memory = 1;
    pub.stWndRect.u32Width = pub.stSnsSize.u32Width = 1920;
    pub.stWndRect.u32Height = pub.stSnsSize.u32Height = 1080;
    pub.f32FrameRate = 25.0f;
    pub.enBayer = BAYER_BGGR; /* pinned OpenIngenic SC2310 mode */
    pub.enWDRMode = WDR_MODE_NONE;
    if (vi_call(HI_MPI_ISP_SetPubAttr(0, &pub), "isp_pub_attr")) return 1;
    if (vi_call(HI_MPI_ISP_Init(0), "isp_init")) return 1;
#ifdef OET_SDK_AE
    ISP_EXPOSURE_ATTR_S exposure={0};
    if (vi_call(HI_MPI_ISP_GetExposureAttr(0,&exposure),"sdk_ae_get")) return 1;
    printf("OET_ANTIFLICKER_BEFORE enabled=%u frequency=%u mode=%u\n",
        exposure.stAuto.stAntiflicker.bEnable,exposure.stAuto.stAntiflicker.u8Frequency,
        exposure.stAuto.stAntiflicker.enMode);
    exposure.bByPass=HI_FALSE;
    exposure.enOpType=camera_settings.ae_auto?OP_TYPE_AUTO:OP_TYPE_MANUAL;
    exposure.stAuto.stAntiflicker=(ISP_ANTIFLICKER_S){
        .bEnable=HI_TRUE,.u8Frequency=50,.enMode=ISP_ANTIFLICKER_NORMAL_MODE};
    exposure.stManual=(ISP_ME_ATTR_S){.enExpTimeOpType=OP_TYPE_MANUAL,.enAGainOpType=OP_TYPE_MANUAL,
        .enDGainOpType=OP_TYPE_MANUAL,.enISPDGainOpType=OP_TYPE_MANUAL,
        .u32ExpTime=camera_settings.exposure_us,.u32AGain=1024,.u32DGain=1024,.u32ISPDGain=camera_settings.isp_gain};
    if (vi_call(HI_MPI_ISP_SetExposureAttr(0,&exposure),"sdk_ae_auto") ||
        vi_call(HI_MPI_ISP_GetExposureAttr(0,&exposure),"sdk_ae_readback")) return 1;
    if (exposure.bByPass || exposure.enOpType!=(camera_settings.ae_auto?OP_TYPE_AUTO:OP_TYPE_MANUAL)) return 1;
    if (!exposure.stAuto.stAntiflicker.bEnable || exposure.stAuto.stAntiflicker.u8Frequency!=50 ||
        exposure.stAuto.stAntiflicker.enMode!=ISP_ANTIFLICKER_NORMAL_MODE) return 1;
    printf("OET_ANTIFLICKER_READBACK enabled=%u frequency=%u mode=%u ae_auto=%u\n",
        exposure.stAuto.stAntiflicker.bEnable,exposure.stAuto.stAntiflicker.u8Frequency,
        exposure.stAuto.stAntiflicker.enMode,camera_settings.ae_auto);
    if(!camera_settings.ae_auto && (exposure.stManual.u32ExpTime!=camera_settings.exposure_us ||
        exposure.stManual.u32ISPDGain!=camera_settings.isp_gain)) return 1;
    printf("OET_CAMERA_AE_READBACK auto=%u exposure_us=%u isp_gain=%u\n",camera_settings.ae_auto,
        exposure.stManual.u32ExpTime,exposure.stManual.u32ISPDGain);
#endif
#ifdef OET_SDK_AWB
    ISP_WB_ATTR_S wb = {0};
    ISP_AWB_ATTR_EX_S wb_ex = {0};
    ISP_STATISTICS_CFG_S stats = {0};
    if (vi_call(HI_MPI_ISP_GetWBAttr(0, &wb), "sdk_wb_get") ||
        vi_call(HI_MPI_ISP_GetAWBAttrEx(0, &wb_ex), "sdk_wb_ex_get") ||
        vi_call(HI_MPI_ISP_GetStatisticsConfig(0, &stats), "sdk_wb_stats_get")) return 1;
    vendor_wb_settings(&wb, &wb_ex, &stats);
    if (vi_call(HI_MPI_ISP_SetWBAttr(0, &wb), "sdk_wb_auto") ||
        vi_call(HI_MPI_ISP_SetAWBAttrEx(0, &wb_ex), "sdk_wb_ex_set") ||
        vi_call(HI_MPI_ISP_SetStatisticsConfig(0, &stats), "sdk_wb_stats_set")) return 1;
    ISP_WB_ATTR_S actual = {0};
    if (vi_call(HI_MPI_ISP_GetWBAttr(0, &actual), "sdk_wb_readback")) return 1;
    if (actual.bByPass || actual.enOpType != OP_TYPE_AUTO || !actual.stAuto.bEnable ||
        actual.stAuto.u16RefColorTemp != wb.stAuto.u16RefColorTemp ||
        memcmp(actual.stAuto.au16StaticWB, wb.stAuto.au16StaticWB, sizeof(wb.stAuto.au16StaticWB)) ||
        memcmp(actual.stAuto.as32CurvePara, wb.stAuto.as32CurvePara, sizeof(wb.stAuto.as32CurvePara))) return 1;
    puts("OET_SDK_AWB_AUTO_READBACK_OK");
    ISP_COLORMATRIX_ATTR_S ccm = {0}, ccm_actual = {0};
    ISP_SATURATION_ATTR_S saturation = {.enOpType=OP_TYPE_MANUAL,.stManual.u8Saturation=108};
    if (vi_call(HI_MPI_ISP_GetCCMAttr(0, &ccm), "sdk_ccm_get")) return 1;
    printf("OET_SDK_CCM_INITIAL mode=%u tables=%u iso_fade=%u temp_fade=%u\n",
        ccm.enOpType, ccm.stAuto.u16CCMTabNum, ccm.stAuto.bISOActEn, ccm.stAuto.bTempActEn);
    /* Factory five-point calibration from ISP Colour Management §6.
     * Keep the established manual saturation while qualifying CT interpolation. */
    static const unsigned temperatures[5] = {6764,5758,4617,2926,2534};
    ccm.enOpType = OP_TYPE_AUTO;
    ccm.stAuto.u16CCMTabNum = 5;
    ccm.stAuto.bTempActEn = HI_FALSE;
    for (unsigned i=0; i<5; ++i) {
        ccm.stAuto.astCCMTab[i].u16ColorTemp = temperatures[i];
        sc2310_ccm(temperatures[i], ccm.stAuto.astCCMTab[i].au16CCM);
    }
    if (vi_call(HI_MPI_ISP_SetCCMAttr(0, &ccm), "sdk_ccm_factory_auto") ||
        vi_call(HI_MPI_ISP_SetSaturationAttr(0, &saturation), "sdk_saturation_108") ||
        vi_call(HI_MPI_ISP_GetCCMAttr(0, &ccm_actual), "sdk_ccm_readback") ||
        vi_call(HI_MPI_ISP_GetSaturationAttr(0, &saturation), "sdk_saturation_readback")) return 1;
    if (ccm_actual.enOpType != OP_TYPE_AUTO || ccm_actual.stAuto.u16CCMTabNum != 5 ||
        ccm_actual.stAuto.bTempActEn || saturation.enOpType != OP_TYPE_MANUAL ||
        saturation.stManual.u8Saturation != 108) return 1;
    for (unsigned i=0; i<5; ++i)
        if (ccm_actual.stAuto.astCCMTab[i].u16ColorTemp != temperatures[i] ||
            memcmp(ccm_actual.stAuto.astCCMTab[i].au16CCM, ccm.stAuto.astCCMTab[i].au16CCM,
                sizeof(ccm.stAuto.astCCMTab[i].au16CCM))) return 1;
    puts("OET_SDK_CCM_FACTORY_READBACK_OK tables=5 saturation=108");
#ifdef OET_SDK_AE
    if(!camera_settings.wb_auto) {
        wb.enOpType=OP_TYPE_MANUAL;
        wb.stManual=(ISP_MWB_ATTR_S){.u16Rgain=camera_settings.red,.u16Grgain=256,
            .u16Gbgain=256,.u16Bgain=camera_settings.blue};
        if(vi_call(HI_MPI_ISP_SetWBAttr(0,&wb),"manual_wb") ||
            vi_call(HI_MPI_ISP_GetWBAttr(0,&actual),"manual_wb_readback")) return 1;
        if(actual.enOpType!=OP_TYPE_MANUAL || memcmp(&actual.stManual,&wb.stManual,sizeof(wb.stManual))) return 1;
        ccm.enOpType=OP_TYPE_MANUAL;
        sc2310_ccm(4669,ccm.stManual.au16CCM);
        if(vi_call(HI_MPI_ISP_SetCCMAttr(0,&ccm),"manual_ccm_factory")) return 1;
    }
    printf("OET_CAMERA_WB_READBACK auto=%u red=%u blue=%u\n",camera_settings.wb_auto,
        camera_settings.red,camera_settings.blue);
#endif
#endif
#ifdef OET_SDK_AE
    if(isp_metering_refresh(1))return 1;
#endif
    /* TDE consumes limited BT.601; jpeg_nv21.h expands this range for JPEG. */
    ISP_CSC_ATTR_S csc = {.bEnable=HI_TRUE,.enColorGamut=COLOR_GAMUT_BT601,
        .u8Hue=50,.u8Luma=50,.u8Contr=50,.u8Satu=50,
        .bLimitedRangeEn=HI_TRUE,.bExtCscEn=HI_FALSE,.bCtModeEn=HI_FALSE};
    if (vi_call(HI_MPI_ISP_SetCSCAttr(0,&csc),"isp_csc_video_limited")) return 1;
    ISP_GAMMA_ATTR_S gamma = {.bEnable=HI_TRUE,.enCurveType=ISP_GAMMA_CURVE_USER_DEFINE};
    /* The SDK's named sRGB table differs from the sRGB transfer function. */
    for (unsigned i=0; i<GAMMA_NODE_NUM; ++i) {
        double linear=(double)i/(GAMMA_NODE_NUM-1);
        double encoded=linear<=0.0031308 ? 12.92*linear : 1.055*pow(linear,1.0/2.4)-0.055;
        gamma.u16Table[i]=(HI_U16)(encoded*4095.0+0.5);
    }
    if (vi_call(HI_MPI_ISP_SetGammaAttr(0,&gamma),"isp_gamma_srgb_explicit")) return 1;
    if (vi_call(HI_MPI_ISP_GetGammaAttr(0,&gamma),"isp_gamma_readback")) return 1;
    if (!gamma.bEnable || gamma.enCurveType != ISP_GAMMA_CURVE_USER_DEFINE) return 1;
    if (pthread_create(&isp_thread, NULL, isp_run_thread, NULL)) return 1;
    isp_thread_started = 1;
#ifdef OET_SDK_AE
    puts("OET_ISP_STARTED sdk_ae_frame_sync_exposure");
#else
    puts("OET_ISP_STARTED fixed_mode_no_sensor_callbacks_writes");
#endif
    return 0;
}
static int isp_cleanup(void)
{
    int failed = 0;
    if (isp_memory) failed |= vi_call(HI_MPI_ISP_Exit(0), "isp_exit");
    if (isp_thread_started && pthread_join(isp_thread, NULL)) failed = 1;
#ifdef OET_SDK_AWB
    if (isp_awb_sensor_registered) failed |= vi_call(HI_MPI_AWB_SensorUnRegCallBack(0, &fixed_awb, 2310), "unregister_sdk_awb_sensor");
    if (isp_awb_registered) failed |= vi_call(HI_MPI_AWB_UnRegister(0, &fixed_awb), "unregister_sdk_awb");
#else
    if (isp_awb_registered) failed |= vi_call(HI_MPI_ISP_AWBLibUnRegCallBack(0, &fixed_awb), "unregister_fixed_awb");
#endif
#ifdef OET_SDK_AE
    if (isp_ae_sensor_registered) failed |= vi_call(HI_MPI_AE_SensorUnRegCallBack(0,&fixed_ae,2310),"unregister_sdk_ae_sensor");
    if (isp_ae_registered) failed |= vi_call(HI_MPI_AE_UnRegister(0,&fixed_ae),"unregister_sdk_ae");
#else
    if (isp_ae_registered) failed |= vi_call(HI_MPI_ISP_AELibUnRegCallBack(0, &fixed_ae), "unregister_fixed_ae");
#endif
    if (isp_registered) failed |= vi_call(HI_MPI_ISP_SensorUnRegCallBack(0, 2310), "isp_unregister_sensor");
    if (!failed) puts("OET_ISP_CLEANUP_OK");
    return failed;
}
