#include <linux/fb.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
static int replay_fb_fd=-1;
static uint8_t *replay_fb_map,*replay_fb_saved;
static struct fb_var_screeninfo replay_fb_original,replay_fb_current;
static int replay_fb_open(void) {
    struct fb_fix_screeninfo fix;struct fb_var_screeninfo var;
    replay_fb_fd=open("/dev/fb1",O_RDWR|O_CLOEXEC|O_NOFOLLOW);
    if(replay_fb_fd<0 || ioctl(replay_fb_fd,FBIOGET_FSCREENINFO,&fix) || ioctl(replay_fb_fd,FBIOGET_VSCREENINFO,&var))return 1;
    /* Same qualified surface as fb_native_preview.h; never change its mode. */
    if(memcmp(fix.id,"oet_fb",sizeof("oet_fb")) || fix.type!=FB_TYPE_PACKED_PIXELS || fix.visual!=FB_VISUAL_TRUECOLOR ||
       var.xres!=600 || var.yres!=1024 || var.xres_virtual!=600 || var.yres_virtual!=2048 ||
       var.bits_per_pixel!=16 || fix.line_length!=1200 || fix.smem_len!=2457600 ||
       var.red.offset!=10 || var.green.offset!=5 || var.blue.offset!=0 || var.transp.offset!=15 ||
       var.red.length!=5 || var.green.length!=5 || var.blue.length!=5 || var.transp.length!=1)return 1;
    replay_fb_saved=malloc(2457600);
    if(!replay_fb_saved)return 1;
    replay_fb_map=mmap(NULL,2457600,PROT_READ|PROT_WRITE,MAP_SHARED,replay_fb_fd,0);
    if(replay_fb_map==MAP_FAILED) {replay_fb_map=NULL;return 1;}
    memcpy(replay_fb_saved,replay_fb_map,2457600);
    replay_fb_original=replay_fb_current=var;
    puts("OET_REPLAY_FB_READY");return 0;
}
static void replay_fb_prepare(const uint16_t *pixels) {
    replay_fb_current.yoffset=replay_fb_current.yoffset?0:1024;
    memcpy(replay_fb_map+(size_t)replay_fb_current.yoffset*1200,pixels,1228800);
}
static int replay_fb_present(void) {
    if(ioctl(replay_fb_fd,FBIOPAN_DISPLAY,&replay_fb_current)) {
        perror("replay framebuffer pan");return 1;
    }
    return 0;
}
static int replay_fb_close(void) {
    int bad=0;
    if(replay_fb_map) {
        memcpy(replay_fb_map,replay_fb_saved,2457600);
        bad=memcmp(replay_fb_map,replay_fb_saved,2457600)!=0;
        bad|=ioctl(replay_fb_fd,FBIOPAN_DISPLAY,&replay_fb_original)!=0;
        bad|=munmap(replay_fb_map,2457600)!=0;
        if(!bad)puts("OET_REPLAY_FB_RESTORED");
    }
    free(replay_fb_saved);
    if(replay_fb_fd>=0)bad|=close(replay_fb_fd)!=0;
    return bad;
}
