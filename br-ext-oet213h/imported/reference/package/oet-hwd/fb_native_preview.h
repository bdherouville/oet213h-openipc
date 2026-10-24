/* RAM preview on the qualified fb1 only. Runner suspends the pinned LVGL UI.
 * Save/restore both pages; use existing converter then rotate left for portrait. */
#include <linux/fb.h>
#include <stdlib.h>
#include <sys/mman.h>
#ifdef OET_TDE_PREVIEW
#include "tde_nv21.h"
static int preview_tde_opened;
static HI_U64 preview_tde_phys;
static void *preview_tde_pixels;
#endif
#include "../oet-preview/oet_preview.h"
#include "../oet-preview/oet_preview_rotate.h"
#include "../oet-preview/oet_countdown.h"
#include "../oet-preview/oet_print_format.h"
static unsigned preview_print_shots=1;
static unsigned preview_countdown_ms;
static int preview_hold_frame;
static int preview_guest_controls;
#ifndef OET_PREVIEW_WIDTH
#define OET_PREVIEW_WIDTH OET_COLOR_WIDTH
#define OET_PREVIEW_HEIGHT OET_COLOR_HEIGHT
#endif
static int preview_fd = -1;
static unsigned char *preview_map, *preview_saved, *preview_landscape, *preview_portrait;
static const uint16_t *preview_overlay;
static size_t preview_bytes;
static unsigned char *preview_yuv;
static double preview_input_copy_seconds;
static double preview_map_seconds, preview_convert_seconds, preview_rotate_seconds, preview_copy_seconds;
static unsigned preview_frame_count;
static double preview_now(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}
static void preview_session_overlay(void)
{
    uint16_t *pixels=(uint16_t *)preview_portrait;
#ifdef OET_SDK_AE
    if(isp_metering_point.x>=0) {
        int left=preview_guest_controls?50:12, width=preview_guest_controls?500:576;
        int height=preview_guest_controls?888:1024;
        int cx=left+isp_metering_point.y*width/1000;
        int cy=(999-isp_metering_point.x)*height/1000;
        for(int y=cy-22;y<=cy+22;y++)for(int x=cx-22;x<=cx+22;x++)
            if(x>=left && x<left+width && y>=0 && y<height &&
               (abs(x-cx)>=20 || abs(y-cy)>=20))pixels[y*600+x]=0xffff;
    }
#endif
    if (!getenv("OET_VIDEO_OVERLAY")) {
        oet_countdown_draw(pixels,preview_countdown_ms);
        if (preview_live) oet_preview_welcome(pixels,preview_overlay,600*1024);
        return;
    }
    FILE *file=fopen("video-overlay","r");
    if (!file) return;
    double deadline=0;unsigned duration=0;
    int valid=fscanf(file,"%lf %u",&deadline,&duration)==2;
    fclose(file);
    double remaining=(deadline-preview_now())*1000;
    if (!valid || !isfinite(remaining) || remaining>3000 || remaining< -60000 ||
        (duration!=5 && duration!=10 && duration!=15)) return;
    oet_video_draw(pixels,(int)remaining,duration*1000);
}
static int preview_open(void)
{
    struct fb_fix_screeninfo fix;
    struct fb_var_screeninfo var;
    preview_fd = open("/dev/fb1", O_RDWR | O_CLOEXEC | O_NOFOLLOW);
    if (preview_fd < 0 || ioctl(preview_fd, FBIOGET_FSCREENINFO, &fix) ||
        ioctl(preview_fd, FBIOGET_VSCREENINFO, &var)) return 1;
    printf("OET_PREVIEW_FB_INFO id=%.16s phys=0x%lx bytes=%u size=%ux%u virtual=%ux%u pitch=%u\n",
        fix.id, (unsigned long)fix.smem_start, fix.smem_len, var.xres, var.yres,
        var.xres_virtual, var.yres_virtual, fix.line_length);
    /* DMA allocation moves between boots. mmap uses fbdev, not a physical address. */
    if (memcmp(fix.id, "oet_fb", sizeof("oet_fb")) ||
        fix.type != FB_TYPE_PACKED_PIXELS || fix.visual != FB_VISUAL_TRUECOLOR ||
        var.xres != 600 || var.yres != 1024 || var.xres_virtual != 600 || var.yres_virtual != 2048 ||
        var.bits_per_pixel != 16 || fix.line_length != 1200 || fix.smem_len != 2457600 ||
        var.red.offset != 10 || var.green.offset != 5 || var.blue.offset != 0 || var.transp.offset != 15 ||
        var.red.length != 5 || var.green.length != 5 || var.blue.length != 5 || var.transp.length != 1)
        return 1;
    preview_bytes = fix.smem_len;
    preview_saved = malloc(preview_bytes);
    preview_landscape = malloc(1024 * 600 * 2);
    preview_portrait = malloc(600 * 1024 * 2);
    preview_yuv = malloc(4096 * 1620);
    if (!preview_saved || !preview_landscape || !preview_portrait || !preview_yuv) return 1;
    for (unsigned i=0;i<600*1024;i++) ((uint16_t *)preview_landscape)[i]=0x8000;
    preview_map = mmap(NULL, preview_bytes, PROT_READ | PROT_WRITE, MAP_SHARED, preview_fd, 0);
    if (preview_map == MAP_FAILED) { preview_map = NULL; return 1; }
    memcpy(preview_saved, preview_map, preview_bytes);
    preview_overlay = (const uint16_t *)(preview_saved + (var.yoffset==1024 ? 1228800 : 0));
#ifdef OET_TDE_PREVIEW
    if (vi_call(HI_TDE2_Open(), "tde_open")) return 1;
    preview_tde_opened = 1;
    if (vi_call(HI_MPI_SYS_MmzAlloc_Cached(&preview_tde_phys, &preview_tde_pixels,
            "oet-tde-preview", NULL, 1200 * 1024), "tde_mmz_alloc")) return 1;
    for (size_t i = 0; i < 600 * 1024; ++i) ((uint16_t *)preview_tde_pixels)[i] = 0x8000;
    if (vi_call(HI_MPI_SYS_MmzFlushCache(preview_tde_phys, preview_tde_pixels,
            1200 * 1024), "tde_mmz_init_flush")) return 1;
#endif
    puts("OET_PREVIEW_FB_READY portrait_ccw_600x1024");
    return 0;
}
static int preview_draw(VIDEO_FRAME_INFO_S *f)
{
#ifdef OET_TDE_PREVIEW
    if (f->stVFrame.u32Width != OET_PREVIEW_WIDTH || f->stVFrame.u32Height != OET_PREVIEW_HEIGHT ||
        f->stVFrame.enPixelFormat != PIXEL_FORMAT_YVU_SEMIPLANAR_420 ||
        f->stVFrame.enCompressMode != COMPRESS_MODE_NONE) return 1;
    for (unsigned p = 0; p < 2; ++p) {
        size_t bytes = (size_t)f->stVFrame.u32Stride[p] * (OET_PREVIEW_HEIGHT / (p ? 2 : 1));
        if (f->stVFrame.u32Stride[p] < OET_PREVIEW_WIDTH || f->stVFrame.u32Stride[p] > 4096 ||
            f->stVFrame.u64PhyAddr[p] < 0x90000000ULL ||
            f->stVFrame.u64PhyAddr[p] > 0x94000000ULL - bytes) return 1;
    }
    TDE2_RECT_S dr = {0, 12, 1024, 576};
    /* Rotation maps source x=136..1023 into portrait y=0..887. Keep full FOV. */
    if (preview_guest_controls) dr = (TDE2_RECT_S){136,50,888,500};
    double mark = preview_now();
    if (vi_call(oet_tde_nv21_resize(f->stVFrame.u64PhyAddr[0],f->stVFrame.u64PhyAddr[1],
            OET_PREVIEW_WIDTH,OET_PREVIEW_HEIGHT,f->stVFrame.u32Stride[0],
            f->stVFrame.u32Stride[1],preview_tde_phys,&dr),"tde_nv21_resize")) return 1;
    /* CPU has no dirty lines after initialization; invalidate before reading DMA output. */
    if (vi_call(HI_MPI_SYS_MmzFlushCache(preview_tde_phys, preview_tde_pixels,
            1200 * 1024), "tde_mmz_read_flush")) return 1;
    /* Diagnostic once per pipeline, on the same held VPSS frame, before overlay. */
    if (preview_frame_count==10 && getenv("OET_PREVIEW_COMPARE")) {
        size_t ybytes=(size_t)f->stVFrame.u32Stride[0]*OET_PREVIEW_HEIGHT;
        size_t uvbytes=(size_t)f->stVFrame.u32Stride[1]*(OET_PREVIEW_HEIGHT/2);
        unsigned char *y=HI_MPI_SYS_Mmap(f->stVFrame.u64PhyAddr[0],ybytes);
        unsigned char *uv=HI_MPI_SYS_Mmap(f->stVFrame.u64PhyAddr[1],uvbytes);
        if (!y || !uv) {
            if (y) HI_MPI_SYS_Munmap(y,ybytes);
            if (uv) HI_MPI_SYS_Munmap(uv,uvbytes);
            return 1;
        }
        memcpy(preview_yuv,y,ybytes);memcpy(preview_yuv+ybytes,uv,uvbytes);
        int bad=HI_MPI_SYS_Munmap(y,ybytes)!=HI_SUCCESS;
        bad|=HI_MPI_SYS_Munmap(uv,uvbytes)!=HI_SUCCESS;
        if (bad) return 1;
        size_t offset=((size_t)dr.s32Ypos*1024+dr.s32Xpos)*2;
        struct oet_preview_argb1555 reference={preview_landscape+offset,2048,1228800-offset,dr.u32Width,dr.u32Height};
        for (unsigned order=0;order<4;++order) {
            struct oet_preview_yuv420sp input={preview_yuv,f->stVFrame.u32Stride[0],ybytes,
                preview_yuv+ybytes,f->stVFrame.u32Stride[1],uvbytes,OET_PREVIEW_WIDTH,OET_PREVIEW_HEIGHT,order};
            if (oet_preview_convert(&input,&reference)!=OET_PREVIEW_OK) return 1;
            unsigned long error[3]={0},swapped=0,n=0;
            for (unsigned py=8;py<dr.u32Height-8;py+=16)
                for (unsigned px=8;px<dr.u32Width-8;px+=16) {
                    size_t i=offset/2+py*1024+px;
                    unsigned a=((uint16_t *)preview_tde_pixels)[i],b=((uint16_t *)preview_landscape)[i];
                    for (unsigned c=0;c<3;++c) error[c]+=abs((int)((a>>(c*5))&31)-(int)((b>>(c*5))&31));
                    swapped+=abs((int)(a&31)-(int)((b>>10)&31))+abs((int)((a>>10)&31)-(int)(b&31));
                    ++n;
                }
            printf("OET_PREVIEW_COMPARE pts=%llu input=%s range=%s samples=%lu mae_R=%.3f mae_G=%.3f mae_B=%.3f rb_swapped_mae=%.3f scale=5bit\n",
                (unsigned long long)f->stVFrame.u64PTS,(order&1)?"NV21":"NV12",order>=2?"full":"limited",n,
                error[2]/(double)n,error[1]/(double)n,error[0]/(double)n,swapped/(2.0*n));
            fflush(stdout);
        }
    }
    preview_convert_seconds += preview_now() - mark;
    mark = preview_now();
    /* ponytail: CPU rotation until the VI/VO hardware path is qualified. */
    oet_preview_rotate_ccw((const uint16_t *)preview_tde_pixels, (uint16_t *)preview_portrait);
    preview_rotate_seconds += preview_now() - mark;
    mark = preview_now();
    /* Both framebuffer pages may be selected by the restored UI state. */
    if (preview_guest_controls) oet_print_preview((uint16_t *)preview_portrait,preview_print_shots);
    preview_session_overlay();
    memcpy(preview_map, preview_portrait, 1200 * (preview_guest_controls ? 888 : 1024));
    memcpy(preview_map + 1200 * 1024, preview_portrait, 1200 * (preview_guest_controls ? 888 : 1024));
    preview_copy_seconds += preview_now() - mark;
    ++preview_frame_count;
    return 0;
#else
    if (f->stVFrame.u32Width != OET_PREVIEW_WIDTH || f->stVFrame.u32Height != OET_PREVIEW_HEIGHT ||
        f->stVFrame.enPixelFormat != PIXEL_FORMAT_YVU_SEMIPLANAR_420 ||
        f->stVFrame.enCompressMode != COMPRESS_MODE_NONE) return 1;
    size_t ybytes = (size_t)f->stVFrame.u32Stride[0] * OET_PREVIEW_HEIGHT;
    size_t uvbytes = (size_t)f->stVFrame.u32Stride[1] * (OET_PREVIEW_HEIGHT / 2);
    if (f->stVFrame.u32Stride[0] < OET_PREVIEW_WIDTH || f->stVFrame.u32Stride[0] > 4096 ||
        f->stVFrame.u32Stride[1] < OET_PREVIEW_WIDTH || f->stVFrame.u32Stride[1] > 4096 ||
        f->stVFrame.u64PhyAddr[0] < 0x90000000ULL || f->stVFrame.u64PhyAddr[0] > 0x94000000ULL-ybytes ||
        f->stVFrame.u64PhyAddr[1] < 0x90000000ULL || f->stVFrame.u64PhyAddr[1] > 0x94000000ULL-uvbytes) return 1;
    double mark = preview_now();
    unsigned char *y = HI_MPI_SYS_Mmap(f->stVFrame.u64PhyAddr[0], ybytes);
    unsigned char *uv = HI_MPI_SYS_Mmap(f->stVFrame.u64PhyAddr[1], uvbytes);
    int failed = !y || !uv;
    preview_map_seconds += preview_now() - mark;
    if (!failed) {
        mark = preview_now();
        memcpy(preview_yuv, y, ybytes);
        memcpy(preview_yuv+ybytes, uv, uvbytes);
        preview_input_copy_seconds += preview_now() - mark;
        struct oet_preview_yuv420sp src = {preview_yuv, f->stVFrame.u32Stride[0], ybytes,
            preview_yuv+ybytes, f->stVFrame.u32Stride[1], uvbytes, OET_PREVIEW_WIDTH, OET_PREVIEW_HEIGHT, OET_PREVIEW_NV21};
        struct oet_preview_argb1555 dst = {preview_landscape, 2048, 1024*600*2, 1024, 600};
        if (preview_guest_controls) {
            unsigned offset=(50*1024+136)*2;
            dst=(struct oet_preview_argb1555){preview_landscape+offset,2048,1024*600*2-offset,888,500};
        }
        mark = preview_now();
        failed = oet_preview_convert(&src, &dst) != OET_PREVIEW_OK;
        preview_convert_seconds += preview_now() - mark;
        mark = preview_now();
        if (!failed) oet_preview_rotate_ccw((const uint16_t *)preview_landscape, (uint16_t *)preview_portrait);
        preview_rotate_seconds += preview_now() - mark;
        mark = preview_now();
        if (!failed) {
            if (preview_guest_controls) oet_print_preview((uint16_t *)preview_portrait,preview_print_shots);
            preview_session_overlay();
            memcpy(preview_map, preview_portrait, 1200 * (preview_guest_controls ? 888 : 1024));
            memcpy(preview_map + 1228800, preview_portrait, 1200 * (preview_guest_controls ? 888 : 1024));
            ++preview_frame_count;
        }
        preview_copy_seconds += preview_now() - mark;
    }
    if (y) failed |= vi_call(HI_MPI_SYS_Munmap(y, ybytes), "preview_unmap_y");
    if (uv) failed |= vi_call(HI_MPI_SYS_Munmap(uv, uvbytes), "preview_unmap_uv");
    return failed;
#endif
}
#ifdef OET_JPEG_CAPTURE
static void preview_processing(unsigned done, unsigned total)
{
    if (!preview_map || !preview_guest_controls || !getenv("OET_CAPTURE_HOLD_FRAME")) return;
    oet_processing_draw((uint16_t *)preview_portrait,done,total);
    size_t offset=812*1200, bytes=40*1200;
    memcpy(preview_map+offset,preview_portrait+offset,bytes);
    memcpy(preview_map+1228800+offset,preview_portrait+offset,bytes);
    if (!done || done==total) {
        printf("OET_PROCESSING_PROGRESS rows=%u total=%u\n",done,total);fflush(stdout);
    }
}
static void preview_shutter(void)
{
    if (!preview_map || !preview_guest_controls || !getenv("OET_CAPTURE_HOLD_FRAME")) return;
    size_t bytes = 1200 * 888;
    memset(preview_map, 0xff, bytes);
    memset(preview_map + 1200 * 1024, 0xff, bytes);
    struct timespec pause = {0, 60000000};
    nanosleep(&pause, NULL);
    memcpy(preview_map, preview_portrait, bytes);
    memcpy(preview_map + 1200 * 1024, preview_portrait, bytes);
    puts("OET_SHUTTER_FLASH");
}
#endif

static int preview_close(void)
{
    int failed = 0;
#ifdef OET_TDE_PREVIEW
    if (preview_tde_opened) HI_TDE2_Close();
    if (preview_tde_pixels) failed |= vi_call(HI_MPI_SYS_MmzFree(preview_tde_phys, preview_tde_pixels), "tde_mmz_free");
#endif
    printf("OET_PREVIEW_COST frames=%u map_s=%.6f convert_s=%.6f rotate_s=%.6f copy_s=%.6f\n",
        preview_frame_count, preview_map_seconds, preview_convert_seconds, preview_rotate_seconds, preview_copy_seconds);
    printf("OET_PREVIEW_INPUT_COPY seconds=%.6f\n", preview_input_copy_seconds);
    if (preview_map) {
        if (preview_frame_count && getenv("OET_VIDEO_OVERLAY") && getenv("OET_CAPTURE_HOLD_FRAME"))
            preview_hold_frame = 1;
        if (!preview_hold_frame) memcpy(preview_map, preview_saved, preview_bytes);
        failed = munmap(preview_map, preview_bytes) != 0;
        if (!failed) puts(preview_hold_frame ? "OET_PREVIEW_FB_HELD" : "OET_PREVIEW_FB_RESTORED");
    }
    if (preview_fd >= 0 && close(preview_fd)) failed = 1;
    free(preview_saved); free(preview_landscape); free(preview_portrait);
    free(preview_yuv);
    return failed;
}
