/* Software JPEG of a bounded full-resolution NV21 capture. No color tuning. */
#include <setjmp.h>
#include <jpeglib.h>
struct oet_jpeg_error { struct jpeg_error_mgr base; jmp_buf jump; };
static void oet_jpeg_fail(j_common_ptr c)
{
    struct oet_jpeg_error *e = (struct oet_jpeg_error *)c->err;
    (*c->err->output_message)(c);
    longjmp(e->jump, 1);
}
#include "../oet-preview/oet_print_format.h"
static int oet_jpeg_nv21_frames(const char *const *inputs, unsigned count, const char *output, int portrait)
{
    enum { W = 1920, H = 1080, BYTES = W * H * 3 / 2 };
    if ((portrait != 0 && portrait != 1) || (count != 1 && count != 4) || (count == 4 && !portrait)) return 1;
    struct stat st;
    unsigned char *data = malloc((size_t)BYTES * count), *row = malloc(H * 2 * 3);
    if (!data || !row) { free(data); free(row); return 1; }
    for (unsigned frame = 0; frame < count; ++frame) {
    int in = open(inputs[frame], O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
    if (in < 0) { free(data); free(row); return 1; }
    if (fstat(in, &st) || !S_ISREG(st.st_mode) || st.st_size != BYTES) { close(in); free(data); free(row); return 1; }
    size_t received = 0;
    while (received < BYTES) {
        ssize_t n = read(in, data + (size_t)frame * BYTES + received, BYTES - received);
        if (n <= 0) break;
        received += (size_t)n;
    }
    close(in);
    if (received != BYTES) { free(data); free(row); return 1; }
    }
    int out = open(output, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (out < 0) { free(data); free(row); return 1; }
    FILE *file = fdopen(out, "wb");
    if (!file) { close(out); unlink(output); free(data); free(row); return 1; }
    struct jpeg_compress_struct *c = calloc(1, sizeof(*c));
    struct oet_jpeg_error error;
    int failed = 0;
    if (!c) { fclose(file); unlink(output); free(data); free(row); return 1; }
    c->err = jpeg_std_error(&error.base);
    error.base.error_exit = oet_jpeg_fail;
    if (setjmp(error.jump)) { failed = 1; goto done; }
    jpeg_create_compress(c);
    jpeg_stdio_dest(c, file);
    c->image_width = portrait ? OET_PRINT_W : W;
    c->image_height = portrait ? OET_PRINT_H : H;
    c->input_components = 3; c->in_color_space = JCS_YCbCr;
    jpeg_set_defaults(c);
    if (portrait) { c->density_unit=1; c->X_density=OET_PRINT_DPI; c->Y_density=OET_PRINT_DPI; }
    jpeg_set_quality(c, 90, TRUE);
    jpeg_start_compress(c, TRUE);
    while (c->next_scanline < c->image_height) {
#ifdef OET_JPEG_PROGRESS
        if (!(c->next_scanline%32)) OET_JPEG_PROGRESS(c->next_scanline,c->image_height);
#endif
        unsigned y = c->next_scanline;
        for (unsigned x = 0; x < c->image_width; ++x) {
            /* Same counterclockwise orientation as the qualified fb preview. */
            unsigned frame = count == 4 ? (y>=OET_PRINT_H/2)*2+(x>=OET_PRINT_W/2) : 0;
            unsigned sx=x,sy=y;
            if (portrait) {
                unsigned left,top,iw,ih,start,width;
                oet_print_tile(count,frame,&left,&top,&iw,&ih);
                if (x<left || x>=left+iw || y<top || y>=top+ih) {
                    row[x*3]=255;row[x*3+1]=128;row[x*3+2]=128;
                    continue;
                }
                oet_print_crop_size(iw,ih,&start,&width);
                sy=(x-left)*H/iw;
                sx=start+width-1-(y-top)*width/ih;
            }
            const unsigned char *pixels = data + (size_t)frame * BYTES;
            unsigned uv = W * H + (sy / 2) * W + (sx & ~1u);
            /* VI SDR8 NV21 is limited-range YCbCr; JPEG uses full range. */
            int luma = ((int)pixels[sy * W + sx] - 16) * 255 / 219;
            int cb = ((int)pixels[uv + 1] - 128) * 255 / 224 + 128;
            int cr = ((int)pixels[uv] - 128) * 255 / 224 + 128;
            row[x * 3] = luma < 0 ? 0 : luma > 255 ? 255 : luma;
            row[x * 3 + 1] = cb < 0 ? 0 : cb > 255 ? 255 : cb;
            row[x * 3 + 2] = cr < 0 ? 0 : cr > 255 ? 255 : cr;
        }
        JSAMPROW rows[1] = {row};
        if (jpeg_write_scanlines(c, rows, 1) != 1) { failed = 1; goto done; }
    }
    jpeg_finish_compress(c);
#ifdef OET_JPEG_PROGRESS
    OET_JPEG_PROGRESS(c->image_height,c->image_height);
#endif
done:
    jpeg_destroy_compress(c);
    if (fclose(file)) failed = 1;
    if (failed) unlink(output);
    free(c); free(data); free(row);
    return failed;
}
static int oet_jpeg_nv21(const char *input, const char *output, int portrait)
{
    return oet_jpeg_nv21_frames(&input, 1, output, portrait);
}
