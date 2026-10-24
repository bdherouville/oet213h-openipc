#ifndef OET_COUNTDOWN_H
#define OET_COUNTDOWN_H
#include <stdint.h>
#include <math.h>

/* Frame PTS is in microseconds. A delayed frame never triggers a burst of shots. */
struct oet_shot_clock { uint64_t deadline; unsigned taken, total; };
static inline unsigned oet_shot_remaining(const struct oet_shot_clock *c, uint64_t pts)
{
    return pts >= c->deadline ? 0 : (unsigned)((c->deadline - pts + 999) / 1000);
}
static inline int oet_shot_due(struct oet_shot_clock *c, uint64_t pts)
{
    if (c->taken >= c->total || pts < c->deadline) return 0;
    ++c->taken;
    c->deadline = pts + 3000000;
    return 1;
}

/* Qualified 600x1024 ARGB1555 portrait buffer, before either fb page is copied.
 * Cache ring angles once: no trigonometry in the per-frame loop. */
static inline void oet_countdown_draw(uint16_t *pixels, unsigned remaining_ms)
{
    static uint16_t angles[241 * 241];
    static int initialized;
    if (!remaining_ms || remaining_ms > 3000) return;
    if (!initialized) {
        for (int y = -120; y <= 120; ++y)
            for (int x = -120; x <= 120; ++x) {
                int r2 = x*x + y*y;
                if (r2 < 108*108 || r2 > 120*120) continue;
                double a = atan2((double)x, (double)-y);
                if (a < 0) a += 6.283185307179586;
                angles[(y+120)*241+x+120] = 1 + (unsigned)(a * 3000 / 6.283185307179586);
            }
        initialized = 1;
    }
    for (int y = -120; y <= 120; ++y)
        for (int x = -120; x <= 120; ++x) {
            unsigned at = (unsigned)((460+y)*600 + 300+x);
            if (x*x+y*y < 108*108)
                pixels[at] = 0x8000 | ((pixels[at] & 0x7bde) >> 1);
            unsigned a = angles[(y+120)*241+x+120];
            if (a) pixels[at] = a <= remaining_ms ? 0xf6c9 : 0x94a5;
        }
    /* ponytail: compact bitmap digits until the handoff Barlow font is embedded. */
    static const unsigned char digits[3][5] = {{2,6,2,2,7},{7,1,7,4,7},{7,1,7,1,7}};
    unsigned digit = (remaining_ms + 999) / 1000 - 1;
    for (unsigned y = 0; y < 120; ++y)
        for (unsigned x = 0; x < 72; ++x)
            if (digits[digit][y/24] & (4 >> (x/24)))
                pixels[(400+y)*600 + 264+x] = 0xffff;
}
/* Encoding progress on the held frame; never modifies the saved photograph. */
static inline void oet_processing_draw(uint16_t *pixels, unsigned done, unsigned total)
{
    unsigned filled = total ? (done > total ? 400 : done * 400 / total) : 0;
    for (unsigned y=812;y<852;y++)
        for (unsigned x=88;x<512;x++)
            pixels[y*600+x] = y>=824 && y<840 && x>=100 && x<500
                ? (x-100<filled ? 0xf6c9 : 0x94a5) : 0x8000;
}
/* Display only: the mux trims from audio PTS, never from this progress bar. */
static inline void oet_video_draw(uint16_t *pixels, int until_record_ms, unsigned duration_ms)
{
    if (until_record_ms>0) {
        oet_countdown_draw(pixels,(unsigned)until_record_ms);
        return;
    }
    for (int y=-12;y<=12;y++) for (int x=-12;x<=12;x++)
        if (x*x+y*y<=144) pixels[(60+y)*600+50+x]=0xfc00;
    unsigned elapsed=(unsigned)(-(int64_t)until_record_ms);
    oet_processing_draw(pixels,elapsed<duration_ms?duration_ms-elapsed:0,duration_ms);
}
#endif
