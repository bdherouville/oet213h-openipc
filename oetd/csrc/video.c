/* Camera band of the oetd screen: VI (cam.c) -> VPSS channel 338x600 (VI rotated) -> TDE NV21 to ARGB1555 into an
 * MMZ buffer -> memcpy into the top rows of /dev/fb1 (TDE rejects fb1's DMA memory: it is not MMZ). No VO layer exists on this board. The patterns are the board-proven
 * ones in br-ext-oet213h/imported/reference/package/oet-hwd/{vpss_native_preview.h,tde_nv21.h}.
 * H.264 for services: VPSS chn 0 (1920x1080, the sensor's landscape frame) bound to VENC chn 0, read by oetd's
 * `stream h264` (oet_h264_*). The encoder settings are the board-proven ones of oet-hwd/venc_native_capture.h.
 * Returns 0 on success; failures print the MPI rc. */
#include <fcntl.h>
#include <linux/fb.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>
#include "hi_common.h"
#include "hi_comm_vb.h"
#include "hi_comm_vpss.h"
#include "hi_tde_api.h"
#include "mpi_sys.h"
#include "mpi_venc.h"
#include "mpi_vpss.h"
#include <sys/select.h>

#define BAND_W 338 /* the portrait video, centred at the top of the 600 wide screen */
#define BAND_H 600
#define SRC_W 600 /* the VPSS band, landscape: VI/VPSS rotation gave no frames, TDE rotates it */
#define SRC_H 338
#define SRC_STRIDE 1200
#define VIDEO_ROTATION TDE_ROTATE_CLOCKWISE_270 /* = 90 counter-clockwise; the single place to flip (CLOCKWISE_90) */
#define SCREEN_W 600
#define FB_STRIDE 1200 /* 600 pixels * 2 bytes */
#define BUF_STRIDE 688 /* 338 * 2 bytes, aligned to 16 */

int oet_cam_start(void);
int oet_cam_stop(void);

/* Where the band goes on screen; oetd moves or hides it when the layout changes (oet_video_place). */
static volatile int band_x = 131, band_y = 0, band_on = 1;
static HI_U64 band_phys, tmp_phys;
static void *band_virt, *tmp_virt;
static unsigned char *fb_map;
#define BAND_BYTES (BAND_H * BUF_STRIDE)
#define FB_BYTES (1024 * FB_STRIDE) /* the whole screen: the band can sit at y up to 424 */
static pthread_t thread;
static volatile int running;
static volatile unsigned frames;
static int vpss_grp, vpss_chn, vpss_run, vpss_bound, tde_open;
static const MPP_CHN_S vi_src = {HI_ID_VI, 0, 0};
static const MPP_CHN_S vpss_dst = {HI_ID_VPSS, 0, 0};

static int mpi(const char *name, HI_S32 rc)
{
    if (rc != HI_SUCCESS) printf("OET_VIDEO_MPI %s rc=0x%08x\n", name, (unsigned)rc);
    return rc != HI_SUCCESS;
}

static int fb_find(void)
{
    struct fb_fix_screeninfo fix;
    struct fb_var_screeninfo var;
    int fd = open("/dev/fb1", O_RDWR | O_CLOEXEC);
    if (fd < 0 || ioctl(fd, FBIOGET_FSCREENINFO, &fix) || ioctl(fd, FBIOGET_VSCREENINFO, &var)) {
        perror("fb1");
        return 1;
    }
    if (var.xres != SCREEN_W || var.yres != 1024 || fix.line_length != FB_STRIDE) {
        printf("OET_VIDEO fb1 geometry %ux%u stride %u unexpected\n", var.xres, var.yres, fix.line_length);
        close(fd);
        return 1;
    }
    fb_map = mmap(NULL, FB_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (fb_map == MAP_FAILED) {
        fb_map = NULL;
        perror("fb1 mmap");
        return 1;
    }
    /* The band goes to page 0; the screen shows page 0 while yoffset is 0. */
    printf("OET_VIDEO fb1 phys=0x%lx yoffset=%u\n", (unsigned long)fix.smem_start, var.yoffset);
    return 0;
}

static int blit(const VIDEO_FRAME_INFO_S *f)
{
    TDE2_MB_S src = {.enMbFmt = TDE2_MB_COLOR_FMT_JPG_YCbCr420MBP, .YPhyAddr = f->stVFrame.u64PhyAddr[0],
                     .CbCrPhyAddr = f->stVFrame.u64PhyAddr[1], .u32YWidth = SRC_W, .u32YHeight = SRC_H,
                     .u32YStride = f->stVFrame.u32Stride[0], .u32CbCrStride = f->stVFrame.u32Stride[1]};
    TDE2_RECT_S sr = {0, 0, SRC_W, SRC_H}, dr = {0, 0, SRC_W, SRC_H}, rr = {0, 0, BAND_W, BAND_H};
    TDE2_SURFACE_S dst = {.PhyAddr = tmp_phys, .enColorFmt = TDE2_COLOR_FMT_ARGB1555, .u32Width = SRC_W,
                          .u32Height = SRC_H, .u32Stride = SRC_STRIDE, .bAlphaMax255 = HI_TRUE};
    TDE2_SURFACE_S rot = {.PhyAddr = band_phys, .enColorFmt = TDE2_COLOR_FMT_ARGB1555, .u32Width = BAND_W,
                          .u32Height = BAND_H, .u32Stride = BUF_STRIDE, .bAlphaMax255 = HI_TRUE};
    TDE2_MBOPT_S opt = {.enResize = TDE2_MBRESIZE_QUALITY_LOW, .bSetOutAlpha = HI_TRUE, .u8OutAlpha = 255};
    TDE_HANDLE job = HI_TDE2_BeginJob();
    if (job < 0) return job;
    int rc = HI_TDE2_MbBlit(job, &src, &sr, &dst, &dr, &opt);
    if (!rc) rc = HI_TDE2_EndJob(job, HI_FALSE, HI_TRUE, 100);
    if (!rc) {
        job = HI_TDE2_BeginJob();
        if (job < 0) return job;
        rc = HI_TDE2_Rotate(job, &dst, &dr, &rot, &rr, VIDEO_ROTATION);
        if (!rc) rc = HI_TDE2_EndJob(job, HI_FALSE, HI_TRUE, 100);
    }
    if (rc) {
        HI_TDE2_CancelJob(job);
        HI_TDE2_Reset();
        return rc;
    }
    int bx = band_x, by = band_y;
    if (band_on)
        for (int y = 0; y < BAND_H; y++) memcpy(fb_map + (by + y) * FB_STRIDE + bx * 2, (char *)band_virt + y * BUF_STRIDE, BAND_W * 2);
    return 0; /* ponytail: one page, tearing possible; flip pages if it shows */
}

/* x, y: top-left of the 338x600 band, already checked by oetd to fit on the 600x1024 screen. */
void oet_video_place(int x, int y, int on)
{
    if (x < 0 || y < 0 || x + BAND_W > SCREEN_W || y + BAND_H > 1024) return;
    band_x = x;
    band_y = y;
    band_on = on;
}

static void *loop(void *unused)
{
    unsigned bad = 0;
    (void)unused;
    while (running) {
        VIDEO_FRAME_INFO_S f = {0};
        HI_S32 rc = HI_MPI_VPSS_GetChnFrame(0, 2, &f, 1200);
        if (rc != HI_SUCCESS) {
            if (bad++ < 3) printf("OET_VIDEO get rc=0x%08x\n", (unsigned)rc);
            continue;
        }
        rc = blit(&f);
        if (rc && bad++ < 3) printf("OET_VIDEO blit rc=0x%08x\n", (unsigned)rc);
        if (rc == 0) frames++;
        HI_MPI_VPSS_ReleaseChnFrame(0, 2, &f);
    }
    return NULL;
}

unsigned oet_video_frames(void) { return frames; }

/* One H.264 reader at a time; the lock also keeps video_stop from tearing VPSS down under a read. */
static pthread_mutex_t venc_lock = PTHREAD_MUTEX_INITIALIZER;
static int venc; /* 1 = created, 2 = receiving, 3 = bound to VPSS chn 0 */
static const MPP_CHN_S vpss_full = {HI_ID_VPSS, 0, 0}, venc_dst = {HI_ID_VENC, 0, 0};

static void h264_down(void)
{
    if (venc > 2) mpi("VENC_UnBind", HI_MPI_SYS_UnBind(&vpss_full, &venc_dst));
    if (venc > 1) mpi("VENC_StopRecvFrame", HI_MPI_VENC_StopRecvFrame(0));
    if (venc) mpi("VENC_DestroyChn", HI_MPI_VENC_DestroyChn(0));
    venc = 0;
}

void oet_h264_stop(void)
{
    pthread_mutex_lock(&venc_lock);
    h264_down();
    pthread_mutex_unlock(&venc_lock);
}

/* CBR baseline at `kbps`, 30 fps (the SC2310 rate measured on the board), GOP 30: one IDR a second. 0 on success, 2 when the camera is off or the encoder busy. */
int oet_h264_start(unsigned kbps)
{
    VENC_CHN_ATTR_S a = {0};
    VENC_RECV_PIC_PARAM_S receive = {.s32RecvPicNum = -1};
    int bad = 2;
    pthread_mutex_lock(&venc_lock);
    if (!vpss_run || venc) goto out;
    a.stVencAttr.enType = PT_H264;
    a.stVencAttr.u32MaxPicWidth = a.stVencAttr.u32PicWidth = 1920;
    a.stVencAttr.u32MaxPicHeight = a.stVencAttr.u32PicHeight = 1080;
    a.stVencAttr.u32BufSize = 1920 * 1080 * 2;
    a.stVencAttr.u32Profile = 0;
    a.stVencAttr.bByFrame = HI_TRUE;
    a.stRcAttr.enRcMode = VENC_RC_MODE_H264CBR;
    a.stRcAttr.stH264Cbr = (VENC_H264_CBR_S){.u32Gop = 30, .u32StatTime = 1, .u32SrcFrameRate = 30, .fr32DstFrameRate = 30, .u32BitRate = kbps};
    a.stGopAttr.enGopMode = VENC_GOPMODE_NORMALP;
    a.stGopAttr.stNormalP.s32IPQpDelta = 2;
    bad = 1;
    if (mpi("VENC_CreateChn", HI_MPI_VENC_CreateChn(0, &a))) goto out;
    venc = 1;
    if (mpi("VENC_StartRecvFrame", HI_MPI_VENC_StartRecvFrame(0, &receive))) goto out;
    venc = 2;
    if (mpi("VENC_Bind", HI_MPI_SYS_Bind(&vpss_full, &venc_dst))) goto out;
    venc = 3;
    bad = 0;
out:
    if (bad == 1) h264_down();
    pthread_mutex_unlock(&venc_lock);
    return bad;
}

/* The next encoded frame (Annex B, all its NAL units) into buf: its size, 0 when none came in 2 s,
 * -1 when the encoder is gone or the frame is larger than cap. */
int oet_h264_read(unsigned char *buf, unsigned cap)
{
    VENC_PACK_S packs[16];
    VENC_STREAM_S stream = {.pstPack = packs};
    VENC_CHN_STATUS_S status = {0};
    struct timeval wait = {.tv_sec = 2};
    fd_set set;
    int n = -1, fd;
    pthread_mutex_lock(&venc_lock);
    if (venc < 3 || (fd = HI_MPI_VENC_GetFd(0)) < 0 || fd >= FD_SETSIZE) goto out;
    FD_ZERO(&set);
    FD_SET(fd, &set);
    n = select(fd + 1, &set, NULL, NULL, &wait);
    if (n <= 0) {
        n = 0; /* timeout or EINTR: the caller asks again */
        goto out;
    }
    n = -1;
    if (mpi("VENC_QueryStatus", HI_MPI_VENC_QueryStatus(0, &status)) || !status.u32CurPacks) goto out;
    if (status.u32CurPacks > 16) {
        printf("OET_VIDEO h264 frame has %u packs, over 16: stream ends\n", status.u32CurPacks);
        goto out;
    }
    stream.u32PackCount = status.u32CurPacks;
    if (mpi("VENC_GetStream", HI_MPI_VENC_GetStream(0, &stream, HI_FALSE))) goto out;
    unsigned len = 0, over = 0;
    for (unsigned i = 0; i < stream.u32PackCount; i++) {
        VENC_PACK_S *p = &packs[i];
        unsigned k = p->u32Len - p->u32Offset;
        if (p->u32Offset > p->u32Len || len + k > cap) {
            over = 1;
            break;
        }
        memcpy(buf + len, p->pu8Addr + p->u32Offset, k);
        len += k;
    }
    mpi("VENC_ReleaseStream", HI_MPI_VENC_ReleaseStream(0, &stream));
    if (!over) n = len;
out:
    pthread_mutex_unlock(&venc_lock);
    return n;
}

int oet_video_stop(void)
{
    int bad = 0;
    oet_h264_stop(); /* VENC is bound to VPSS chn 0: it goes first */
    if (running) {
        running = 0;
        pthread_join(thread, NULL);
    }
    if (vpss_bound) bad |= mpi("UnBind", HI_MPI_SYS_UnBind(&vi_src, &vpss_dst));
    if (vpss_run) bad |= mpi("StopGrp", HI_MPI_VPSS_StopGrp(0));
    if (vpss_chn) bad |= mpi("DisableChn", HI_MPI_VPSS_DisableChn(0, 2)) | mpi("DisableChn0", HI_MPI_VPSS_DisableChn(0, 0));
    if (vpss_grp) bad |= mpi("DestroyGrp", HI_MPI_VPSS_DestroyGrp(0));
    if (tde_open) HI_TDE2_Close();
    if (band_virt) HI_MPI_SYS_MmzFree(band_phys, band_virt);
    if (tmp_virt) HI_MPI_SYS_MmzFree(tmp_phys, tmp_virt);
    tmp_virt = NULL;
    if (fb_map) munmap(fb_map, FB_BYTES);
    band_virt = NULL;
    fb_map = NULL;
    vpss_bound = vpss_run = vpss_chn = vpss_grp = tde_open = 0;
    return bad | oet_cam_stop();
}

int oet_video_start(void)
{
    VPSS_GRP_ATTR_S group = {0};
    VPSS_CHN_ATTR_S channel = {0};
    frames = 0;
    if (fb_find()) return 1;
    if (oet_cam_start()) goto fail;
    if (mpi("TDE_Open", HI_TDE2_Open())) goto fail;
    tde_open = 1;
    if (mpi("MmzAllocTmp", HI_MPI_SYS_MmzAlloc(&tmp_phys, &tmp_virt, "oetd-tmp", NULL, SRC_H * SRC_STRIDE))) goto fail;
    if (mpi("MmzAlloc", HI_MPI_SYS_MmzAlloc(&band_phys, &band_virt, "oetd-band", NULL, BAND_BYTES))) goto fail;
    group.u32MaxW = 1920;
    group.u32MaxH = 1080;
    group.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    group.enDynamicRange = DYNAMIC_RANGE_SDR8;
    group.stFrameRate.s32SrcFrameRate = group.stFrameRate.s32DstFrameRate = -1;
    group.stNrAttr.enNrType = VPSS_NR_TYPE_VIDEO;
    group.stNrAttr.enCompressMode = COMPRESS_MODE_NONE;
    group.stNrAttr.enNrMotionMode = NR_MOTION_MODE_NORMAL;
    if (mpi("CreateGrp", HI_MPI_VPSS_CreateGrp(0, &group))) goto fail;
    vpss_grp = 1;
    channel.enChnMode = VPSS_CHN_MODE_USER;
    channel.u32Width = SRC_W;
    channel.u32Height = SRC_H;
    channel.enPixelFormat = PIXEL_FORMAT_YVU_SEMIPLANAR_420;
    channel.enDynamicRange = DYNAMIC_RANGE_SDR8;
    channel.enVideoFormat = VIDEO_FORMAT_LINEAR;
    channel.enCompressMode = COMPRESS_MODE_NONE;
    channel.stFrameRate.s32SrcFrameRate = channel.stFrameRate.s32DstFrameRate = -1;
    channel.u32Depth = 1;
    /* As the reference preview (vpss_native_preview.h): the band on chn 2, chn 0 at full size. Chn 0 alone at 600x338 never produced a frame. */
    if (mpi("SetChnAttr", HI_MPI_VPSS_SetChnAttr(0, 2, &channel)) || mpi("EnableChn", HI_MPI_VPSS_EnableChn(0, 2))) goto fail;
    vpss_chn = 1;
    channel.u32Width = 1920;
    channel.u32Height = 1080;
    if (mpi("SetChnAttr0", HI_MPI_VPSS_SetChnAttr(0, 0, &channel)) || mpi("EnableChn0", HI_MPI_VPSS_EnableChn(0, 0))) goto fail;
    vpss_chn = 1;
    if (mpi("StartGrp", HI_MPI_VPSS_StartGrp(0))) goto fail;
    vpss_run = 1;
    if (mpi("Bind", HI_MPI_SYS_Bind(&vi_src, &vpss_dst))) goto fail;
    vpss_bound = 1;
    running = 1;
    if (pthread_create(&thread, NULL, loop, NULL)) {
        running = 0;
        goto fail;
    }
    return 0;
fail:
    oet_video_stop();
    return 1;
}
