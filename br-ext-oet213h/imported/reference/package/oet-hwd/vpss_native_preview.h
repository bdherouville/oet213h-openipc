/* Bounded SDK VI -> VPSS binding. VI/RAW remain full resolution. */
#include "mpi_vpss.h"
static int preview_vpss_group, preview_vpss_channel, preview_vpss_started;
static int preview_vpss_bound;
static int preview_vpss_full_channel;
#ifdef OET_H264_REPLAY
static int preview_vpss_replay_channel;
#endif
static const MPP_CHN_S preview_vi_source = {HI_ID_VI, 0, 0};
static const MPP_CHN_S preview_vpss_target = {HI_ID_VPSS, 0, 0};
static double preview_vpss_seconds;
static int preview_vpss_open(void)
{
    VPSS_GRP_ATTR_S group = {0};
    VPSS_CHN_ATTR_S channel = {0};
    group.u32MaxW = 1920; group.u32MaxH = 1080;
    group.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    group.enDynamicRange = DYNAMIC_RANGE_SDR8;
    group.stFrameRate.s32SrcFrameRate = -1;
    group.stFrameRate.s32DstFrameRate = -1;
    group.bNrEn = camera_settings.temporal_nr ? HI_TRUE : HI_FALSE;
#ifdef OET_VPSS_NR_TRIAL
    group.bNrEn = HI_TRUE;
#endif
    group.stNrAttr.enNrType = VPSS_NR_TYPE_VIDEO;
    group.stNrAttr.enCompressMode = COMPRESS_MODE_NONE;
    group.stNrAttr.enNrMotionMode = NR_MOTION_MODE_NORMAL;
    if (vi_call(HI_MPI_VPSS_CreateGrp(0, &group), "vpss_create")) return 1;
    preview_vpss_group = 1;
    VPSS_GRP_ATTR_S actual = {0};
    if (vi_call(HI_MPI_VPSS_GetGrpAttr(0, &actual), "vpss_nr_readback")) return 1;
    if (actual.bNrEn != group.bNrEn || actual.stNrAttr.enNrType != VPSS_NR_TYPE_VIDEO ||
        actual.stNrAttr.enCompressMode != COMPRESS_MODE_NONE ||
        actual.stNrAttr.enNrMotionMode != NR_MOTION_MODE_NORMAL) return 1;
    printf("OET_CAMERA_NR_READBACK enabled=%u readback=OK\n", (unsigned)actual.bNrEn);
#ifdef OET_VPSS_NR_TRIAL
    puts("OET_VPSS_NR_TRIAL enabled=1 type=video reference=uncompressed motion=normal readback=OK");
#endif
    channel.enChnMode = VPSS_CHN_MODE_USER;
    channel.u32Width = OET_PREVIEW_WIDTH; channel.u32Height = OET_PREVIEW_HEIGHT;
    channel.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    /* D8: this TDE path reads interleaved VU. Keep preview and JPEG in NV21. */
    channel.enDynamicRange = DYNAMIC_RANGE_SDR8;
    channel.enVideoFormat = VIDEO_FORMAT_LINEAR;
    channel.enCompressMode = COMPRESS_MODE_NONE;
    channel.stFrameRate.s32SrcFrameRate = -1;
    channel.stFrameRate.s32DstFrameRate = -1;
    channel.u32Depth = 1;
    if (vi_call(HI_MPI_VPSS_SetChnAttr(0, 2, &channel), "vpss_channel")) return 1;
    if (vi_call(HI_MPI_VPSS_EnableChn(0, 2), "vpss_enable")) return 1;
    preview_vpss_channel = 1;
    channel.u32Width = 1920; channel.u32Height = 1080;
    channel.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    if (vi_call(HI_MPI_VPSS_SetChnAttr(0, 0, &channel), "vpss_full_channel")) return 1;
    if (vi_call(HI_MPI_VPSS_EnableChn(0, 0), "vpss_full_enable")) return 1;
    preview_vpss_full_channel = 1;
#ifdef OET_H264_REPLAY
    channel.u32Width=1024;channel.u32Height=576;
    if(vi_call(HI_MPI_VPSS_SetChnAttr(0,1,&channel),"vpss_replay_channel"))return 1;
    if(vi_call(HI_MPI_VPSS_EnableChn(0,1),"vpss_replay_enable"))return 1;
    preview_vpss_replay_channel=1;
#endif
    if (vi_call(HI_MPI_VPSS_StartGrp(0), "vpss_start")) return 1;
    preview_vpss_started = 1;
    if (vi_call(HI_MPI_SYS_Bind(&preview_vi_source, &preview_vpss_target), "vi_bind_vpss")) return 1;
    preview_vpss_bound = 1;
    return 0;
}
static int preview_vpss_draw(VIDEO_FRAME_INFO_S *input)
{
    VIDEO_FRAME_INFO_S output = {0};
    (void)input;
    double mark = preview_now();
    if (vi_call(HI_MPI_VPSS_GetChnFrame(0, 2, &output, 1200), "vpss_get")) return 1;
    preview_vpss_seconds += preview_now() - mark;
    if (!preview_frame_count)
        printf("OET_VPSS_FRAME width=%u height=%u stride=%u,%u format=%d pts=%llu\n",
            output.stVFrame.u32Width, output.stVFrame.u32Height,
            output.stVFrame.u32Stride[0], output.stVFrame.u32Stride[1],
            output.stVFrame.enPixelFormat, (unsigned long long)output.stVFrame.u64PTS);
#ifdef OET_PREVIEW_NO_RENDER
    /* Diagnostic build only: retain acquisition/release, isolate drawing cost. */
    (void)preview_draw;
    if (!preview_frame_count) puts("OET_PREVIEW_NO_RENDER diagnostic=1");
    ++preview_frame_count;
    int failed = 0;
#else
    int failed = preview_draw(&output);
#endif
    failed |= vi_call(HI_MPI_VPSS_ReleaseChnFrame(0, 2, &output), "vpss_release");
    return failed;
}
static int preview_vpss_close(void)
{
    int failed = 0;
    if (preview_vpss_bound) failed |= vi_call(HI_MPI_SYS_UnBind(&preview_vi_source, &preview_vpss_target), "vi_unbind_vpss");
    if (preview_vpss_started) failed |= vi_call(HI_MPI_VPSS_StopGrp(0), "vpss_stop");
    if (preview_vpss_channel) failed |= vi_call(HI_MPI_VPSS_DisableChn(0, 2), "vpss_disable");
    if (preview_vpss_full_channel) failed |= vi_call(HI_MPI_VPSS_DisableChn(0, 0), "vpss_full_disable");
#ifdef OET_H264_REPLAY
    if(preview_vpss_replay_channel)failed|=vi_call(HI_MPI_VPSS_DisableChn(0,1),"vpss_replay_disable");
#endif
    if (preview_vpss_group) failed |= vi_call(HI_MPI_VPSS_DestroyGrp(0), "vpss_destroy");
    printf("OET_VPSS_COST seconds=%.6f\n", preview_vpss_seconds);
    if (!failed) puts("OET_VPSS_CLEANUP_OK");
    return failed;
}
