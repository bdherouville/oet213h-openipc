#ifndef OET_PREVIEW_ROTATE_H
#define OET_PREVIEW_ROTATE_H
#include <stdint.h>
/* Fixed board preview geometry; non-overlapping 1228800-byte buffers required. */
static inline void oet_preview_rotate_ccw(const uint16_t *source, uint16_t *destination)
{
    for (unsigned y0=0;y0<1024;y0+=16)
        for (unsigned x0=0;x0<600;x0+=16)
            for (unsigned y=y0;y<y0+16;++y)
                for (unsigned x=x0;x<x0+16 && x<600;++x)
                    destination[y*600+x]=source[x*1024+1023-y];
}
/* Flat welcome background is replaced by dimmed video; text/button stay intact.
 * ponytail: colour key is specific to this flat scene; use an alpha layer for gradients. */
static inline void oet_preview_welcome(uint16_t *video, const uint16_t *overlay, unsigned count)
{
    for (unsigned i=0;i<count;++i)
        video[i] = overlay[i] == 0x8843 ? (uint16_t)(0x8000 | ((video[i] & 0x7bde) >> 1)) : overlay[i];
}
#endif
