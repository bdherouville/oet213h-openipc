/* Mean chroma of a central 64x64 luma patch; NV21 stores V then U. */
#include <stddef.h>
static int nv21_patch(const unsigned char *vu, size_t stride, unsigned width,
                      unsigned height, double *u, double *v)
{
    if (!vu || !u || !v || width < 64 || height < 64 || (width | height) & 1 || stride < width)
        return 1;
    unsigned x = ((width - 64) / 2) & ~1u;
    unsigned y = ((height - 64) / 2) & ~1u;
    unsigned su = 0, sv = 0;
    for (unsigned row = 0; row < 32; ++row)
        for (unsigned col = 0; col < 64; col += 2) {
            sv += vu[(y / 2 + row) * stride + x + col];
            su += vu[(y / 2 + row) * stride + x + col + 1];
        }
    *u = su / 1024.0;
    *v = sv / 1024.0;
    return 0;
}
#ifdef OET_NV21_PATCH_TEST
#include <assert.h>
#include <string.h>
int main(void)
{
    unsigned char frame[96 * 40];
    memset(frame, 0xff, sizeof frame);
    for (unsigned y = 4; y < 36; ++y)
        for (unsigned x = 8; x < 72; x += 2) {
            frame[y * 96 + x] = 140;
            frame[y * 96 + x + 1] = 120;
        }
    double u, v;
    assert(!nv21_patch(frame, 96, 80, 80, &u, &v));
    assert(u == 120 && v == 140);
    assert(nv21_patch(frame, 79, 80, 80, &u, &v));
    assert(nv21_patch(frame, 96, 63, 80, &u, &v));
    return 0;
}
#endif
