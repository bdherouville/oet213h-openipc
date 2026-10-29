/* Camera band of the oetd screen: VI (cam.c) -> VPSS channel 1024x576 -> TDE NV21 to ARGB1555, cropped to the band's
 * aspect and scaled to it (landscape) -> TDE rotate into an MMZ buffer -> memcpy into /dev/fb1 (TDE rejects fb1's DMA memory: it is not MMZ),
 * with oetd's overlay (the widgets drawn over the band, opaque or translucent) on top. No VO layer exists on this board. The patterns are the board-proven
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

#define SRC_W 1024 /* the VPSS band, landscape: VI/VPSS rotation gave no frames, TDE rotates it */
#define SRC_H 576
#define VIDEO_ROTATION TDE_ROTATE_CLOCKWISE_270 /* = 90 counter-clockwise; the single place to flip (CLOCKWISE_90) */
#define SCREEN_W 600
#define SCREEN_H 1024
#define FB_STRIDE 1200 /* 600 pixels * 2 bytes */
#define STRIDE(px) (((px) * 2 + 15) & ~15)

int oet_cam_start(void);
int oet_cam_stop(void);

/* Where the band goes on screen and its size; oetd moves, sizes or hides it when the layout or page changes
 * (oet_video_place). The overlay is what oetd drew over the band: opaque pixels replace the video's. */
static pthread_mutex_t place_lock = PTHREAD_MUTEX_INITIALIZER;
static int band_x = 131, band_y = 0, band_w = 338, band_h = 600, band_on = 1;
static unsigned short overlay[SCREEN_W * SCREEN_H];
/* Translucent overlay pixels, premultiplied once in oet_video_place: alpha (eighths) << 24 | r*a << 16 | g*a << 8 | b*a,
 * so that mixing a frame takes no division. */
static unsigned int veil[SCREEN_W * SCREEN_H];
static unsigned char overlay_row[SCREEN_H]; /* 0 = clear, 1 = some opaque or translucent pixels, 2 = all opaque */
static HI_U64 band_phys, tmp_phys;
static void *band_virt, *tmp_virt;
static unsigned char *fb_map;
#define BAND_BYTES (SCREEN_H * STRIDE(SCREEN_W)) /* the largest band, portrait */
#define TMP_BYTES (SCREEN_W * STRIDE(SCREEN_H))  /* the same, landscape */
#define FB_BYTES (SCREEN_H * FB_STRIDE)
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
    pthread_mutex_lock(&place_lock); /* held to the end: once oet_video_place returns, no frame lands at the old place */
    int bx = band_x, by = band_y, bw = band_w, bh = band_h;
    if (!band_on) {
        pthread_mutex_unlock(&place_lock);
        return 0;
    }
    /* Cover: the source is cropped (centred) to the band's aspect, so the picture is never stretched. The band
     * is bw x bh portrait, so before the rotation it is bh wide and bw high. */
    int sw = SRC_W, sh = SRC_H;
    if (bh * SRC_H > bw * SRC_W) sh = (SRC_W * bw / bh) & ~1;
    else sw = (SRC_H * bh / bw) & ~1;
    TDE2_RECT_S sr = {(SRC_W - sw) / 2 & ~1, (SRC_H - sh) / 2 & ~1, sw, sh}, dr = {0, 0, bh, bw}, rr = {0, 0, bw, bh};
    TDE2_SURFACE_S dst = {.PhyAddr = tmp_phys, .enColorFmt = TDE2_COLOR_FMT_ARGB1555, .u32Width = bh,
                          .u32Height = bw, .u32Stride = STRIDE(bh), .bAlphaMax255 = HI_TRUE};
    TDE2_SURFACE_S rot = {.PhyAddr = band_phys, .enColorFmt = TDE2_COLOR_FMT_ARGB1555, .u32Width = bw,
                          .u32Height = bh, .u32Stride = STRIDE(bw), .bAlphaMax255 = HI_TRUE};
    TDE2_MBOPT_S opt = {.enResize = TDE2_MBRESIZE_QUALITY_LOW, .bSetOutAlpha = HI_TRUE, .u8OutAlpha = 255};
    TDE_HANDLE job = HI_TDE2_BeginJob();
    int rc = job < 0 ? job : HI_TDE2_MbBlit(job, &src, &sr, &dst, &dr, &opt);
    if (!rc) rc = HI_TDE2_EndJob(job, HI_FALSE, HI_TRUE, 100);
    if (!rc) {
        job = HI_TDE2_BeginJob();
        rc = job < 0 ? job : HI_TDE2_Rotate(job, &dst, &dr, &rot, &rr, VIDEO_ROTATION);
        if (!rc) rc = HI_TDE2_EndJob(job, HI_FALSE, HI_TRUE, 100);
    }
    if (rc) {
        if (job >= 0) HI_TDE2_CancelJob(job);
        HI_TDE2_Reset();
        pthread_mutex_unlock(&place_lock);
        return rc;
    }
    /* TDE wrote the band behind the cache: drop the stale lines (the CPU never writes them, nothing to clean). */
    HI_MPI_SYS_MmzFlushCache(band_phys, band_virt, bh * STRIDE(bw));
    for (int y = 0; y < bh; y++) {
        unsigned short *d = (unsigned short *)(fb_map + (by + y) * FB_STRIDE) + bx, *o = overlay + y * bw;
        if (overlay_row[y] == 2) {
            memcpy(d, o, bw * 2);
            continue;
        }
        const unsigned short *vid = (const unsigned short *)((char *)band_virt + y * STRIDE(bw)); /* cached */
        if (!overlay_row[y]) {
            memcpy(d, vid, bw * 2);
            continue;
        }
        /* Composed in a cached row, then one burst into fb1: single-pixel writes to fb1 (uncached) stall. */
        unsigned short row[SCREEN_W];
        for (int x = 0; x < bw; x++) {
            unsigned short p = o[x], v = vid[x];
            if (p & 0x8000) {
                row[x] = p;
            } else if (p) { /* translucent: see veil */
                unsigned q = veil[y * bw + x], i = 8 - (q >> 24);
                row[x] = 0x8000 | (((q >> 16 & 255) + (v >> 10 & 31) * i) >> 3) << 10 |
                         (((q >> 8 & 255) + (v >> 5 & 31) * i) >> 3) << 5 | (((q & 255) + (v & 31) * i) >> 3);
            } else {
                row[x] = v;
            }
        }
        memcpy(d, row, bw * 2);
    }
    pthread_mutex_unlock(&place_lock);
    return 0; /* ponytail: one page, tearing possible; flip pages if it shows */
}

/* The band (already checked by oetd: even sizes of at least 64, on the 600x1024 screen) and the whole screen
 * oetd drew, whose opaque pixels inside the band become the overlay. Only band rows r0..r1 are taken again,
 * unless the band moved or was switched (#12: a small change over a full-screen band). */
void oet_video_place(int x, int y, int w, int h, int on, const unsigned short *screen, int r0, int r1)
{
    if (on && (x < 0 || y < 0 || w < 64 || h < 64 || x + w > SCREEN_W || y + h > SCREEN_H)) return;
    pthread_mutex_lock(&place_lock);
    if (on != band_on || x != band_x || y != band_y || w != band_w || h != band_h) r0 = 0, r1 = h;
    band_on = on;
    if (on) {
        band_x = x, band_y = y, band_w = w, band_h = h;
        for (int r = r0 < 0 ? 0 : r0; r < r1 && r < h; r++) {
            const unsigned short *s = screen + (y + r) * SCREEN_W + x;
            int n = 0, any = 0;
            for (int c = 0; c < w; c++) {
                unsigned p = s[c], a = p >> 12 & 7;
                n += (p & 0x8000) != 0, any |= p;
                if (p && !(p & 0x8000)) /* oetd sans.rs: alpha in eighths, RGB444 */
                    veil[r * w + c] = a << 24 | ((p >> 8 & 15) * 31 / 15 * a) << 16 | ((p >> 4 & 15) * 31 / 15 * a) << 8 | (p & 15) * 31 / 15 * a;
            }
            overlay_row[r] = !any ? 0 : n == w ? 2 : 1;
            memcpy(overlay + r * w, s, w * 2);
        }
    }
    pthread_mutex_unlock(&place_lock);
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

/* The camera picture of the band, without oetd's overlay (the editor's preview: what /dev/fb1 holds there is the
 * app's whole screen when its video is full-screen), every 2nd pixel and row into out (SCREEN_W/2 * SCREEN_H/2
 * pixels). Returns w | h << 16, or 0 when there is no picture. */
unsigned oet_video_grab(unsigned short *out)
{
    unsigned r = 0;
    pthread_mutex_lock(&place_lock); /* blit holds it while TDE writes the band */
    if (band_on && band_virt && frames) {
        int w = band_w / 2, h = (band_h + 1) / 2;
        for (int y = 0; y < h; y++) {
            const unsigned short *s = (const unsigned short *)((char *)band_virt + 2 * y * STRIDE(band_w));
            for (int x = 0; x < w; x++) out[y * w + x] = s[2 * x];
        }
        r = (unsigned)w | (unsigned)h << 16;
    }
    pthread_mutex_unlock(&place_lock);
    return r;
}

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

/* One JPEG of VPSS chn 0 (the full 1920x1080 frame) at `quality` 1-99 into buf: its size, -2 when the camera is
 * off, -1 on any other failure (the MPI rc is printed). VENC chn 1, made and destroyed for each picture. */
int oet_jpeg(unsigned char *buf, unsigned cap, unsigned quality)
{
    VENC_CHN_ATTR_S a = {0};
    VENC_RECV_PIC_PARAM_S receive = {.s32RecvPicNum = 1};
    VENC_JPEG_PARAM_S param;
    VENC_PACK_S packs[16];
    VENC_STREAM_S stream = {.pstPack = packs};
    VENC_CHN_STATUS_S status = {0};
    VIDEO_FRAME_INFO_S f = {0};
    struct timeval wait = {.tv_sec = 2};
    fd_set set;
    int n = -1, made = 0, fd;
    pthread_mutex_lock(&venc_lock); /* keeps video_stop from tearing VPSS down under the picture */
    if (!vpss_run) {
        n = -2;
        goto out;
    }
    a.stVencAttr.enType = PT_JPEG;
    a.stVencAttr.u32MaxPicWidth = a.stVencAttr.u32PicWidth = 1920;
    a.stVencAttr.u32MaxPicHeight = a.stVencAttr.u32PicHeight = 1080;
    a.stVencAttr.u32BufSize = 1920 * 1088; /* jpege wants the 16-aligned height: "at least 2088960" */
    a.stVencAttr.bByFrame = HI_TRUE;
    a.stVencAttr.stAttrJpege.enReceiveMode = VENC_PIC_RECEIVE_SINGLE;
    a.stGopAttr.enGopMode = VENC_GOPMODE_NORMALP;
    if (mpi("JPEG_CreateChn", HI_MPI_VENC_CreateChn(1, &a))) goto out;
    made = 1;
    if (mpi("JPEG_GetJpegParam", HI_MPI_VENC_GetJpegParam(1, &param))) goto out;
    param.u32Qfactor = quality;
    if (mpi("JPEG_SetJpegParam", HI_MPI_VENC_SetJpegParam(1, &param))) goto out;
    if (mpi("JPEG_StartRecvFrame", HI_MPI_VENC_StartRecvFrame(1, &receive))) goto out;
    made = 2;
    if (mpi("JPEG_GetChnFrame", HI_MPI_VPSS_GetChnFrame(0, 0, &f, 1000))) goto out;
    int sent = mpi("JPEG_SendFrame", HI_MPI_VENC_SendFrame(1, &f, 1000));
    HI_MPI_VPSS_ReleaseChnFrame(0, 0, &f);
    if (sent || (fd = HI_MPI_VENC_GetFd(1)) < 0 || fd >= FD_SETSIZE) goto out;
    FD_ZERO(&set);
    FD_SET(fd, &set);
    if (select(fd + 1, &set, NULL, NULL, &wait) <= 0) {
        printf("OET_VIDEO jpeg: no picture in 2 s\n");
        goto out;
    }
    if (mpi("JPEG_QueryStatus", HI_MPI_VENC_QueryStatus(1, &status)) || !status.u32CurPacks || status.u32CurPacks > 16) goto out;
    stream.u32PackCount = status.u32CurPacks;
    if (mpi("JPEG_GetStream", HI_MPI_VENC_GetStream(1, &stream, HI_FALSE))) goto out;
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
    mpi("JPEG_ReleaseStream", HI_MPI_VENC_ReleaseStream(1, &stream));
    if (!over) n = len;
out:
    if (made > 1) mpi("JPEG_StopRecvFrame", HI_MPI_VENC_StopRecvFrame(1));
    if (made) mpi("JPEG_DestroyChn", HI_MPI_VENC_DestroyChn(1));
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
    if (mpi("MmzAllocTmp", HI_MPI_SYS_MmzAlloc(&tmp_phys, &tmp_virt, "oetd-tmp", NULL, TMP_BYTES))) goto fail;
    /* Cached: the CPU reads every band pixel 30 times a second; uncached reads cost most of oetd's CPU. */
    if (mpi("MmzAlloc", HI_MPI_SYS_MmzAlloc_Cached(&band_phys, &band_virt, "oetd-band", NULL, BAND_BYTES))) goto fail;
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
