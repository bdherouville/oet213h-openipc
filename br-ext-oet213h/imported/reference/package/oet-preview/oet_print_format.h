#ifndef OET_PRINT_FORMAT_H
#define OET_PRINT_FORMAT_H
#include <stdint.h>
/* 100x150 mm rounded to whole pixels at 300 dpi; 2 mm borders round to 24 px. */
enum { OET_PRINT_W=1181, OET_PRINT_H=1772, OET_PRINT_DPI=300, OET_PRINT_BORDER=24 };
static inline void oet_print_tile(unsigned count,unsigned frame,unsigned *x,unsigned *y,unsigned *w,unsigned *h)
{
    unsigned cols=count==4 ? 2 : 1;
    unsigned col=frame%cols,row=frame/cols;
    unsigned iw=OET_PRINT_W-(cols+1)*OET_PRINT_BORDER;
    unsigned ih=OET_PRINT_H-(cols+1)*OET_PRINT_BORDER;
    *x=(col+1)*OET_PRINT_BORDER+col*iw/cols;
    *y=(row+1)*OET_PRINT_BORDER+row*ih/cols;
    *w=(col+1)*iw/cols-col*iw/cols;
    *h=(row+1)*ih/cols-row*ih/cols;
}
static inline void oet_print_crop_size(unsigned iw,unsigned ih,unsigned *start,unsigned *width)
{
    *width=(1080*ih/iw)&~1u;
    *start=((1920-*width)/2)&~1u;
}
static inline void oet_print_crop(unsigned count, unsigned *start, unsigned *width)
{
    unsigned x,y,iw,ih;
    oet_print_tile(count,0,&x,&y,&iw,&ih);
    oet_print_crop_size(iw,ih,start,width);
}
/* Mask the JPEG crop on full rotated guest video (x50..549,y0..887).
 * No extra resampling; the NV21 center crop is chroma-aligned within one pixel. */
static inline void oet_print_preview(uint16_t *pixels, unsigned count)
{
    unsigned start,width;
    oet_print_crop(count,&start,&width);
    unsigned tx,ty,iw,ih;
    oet_print_tile(count,0,&tx,&ty,&iw,&ih);
    unsigned border=OET_PRINT_BORDER*500/iw;
    unsigned top=(1920-start-width)*888/1920, bottom=(1920-start)*888/1920;
    for (unsigned y=0;y<888;++y)
        for (unsigned x=0;x<600;++x) {
            if (x>=50 && x<550 && y>=top && y<bottom) continue;
            pixels[y*600+x]=(x>=50-border && x<550+border &&
                y+border>=top && y<bottom+border) ? 0xffff : 0x8000;
        }
}
#endif
