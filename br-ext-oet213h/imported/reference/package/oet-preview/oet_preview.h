#ifndef OET_PREVIEW_H
#define OET_PREVIEW_H

#include <stddef.h>
#include <stdint.h>

enum oet_preview_format {
    OET_PREVIEW_NV12 = 0,
    OET_PREVIEW_NV21 = 1,
    OET_PREVIEW_NV12_FULL = 2,
    OET_PREVIEW_NV21_FULL = 3
};

enum oet_preview_status {
    OET_PREVIEW_OK = 0,
    OET_PREVIEW_INVALID_ARGUMENT,
    OET_PREVIEW_UNSUPPORTED_FORMAT,
    OET_PREVIEW_INVALID_GEOMETRY,
    OET_PREVIEW_TRUNCATED,
    OET_PREVIEW_OVERFLOW,
    OET_PREVIEW_OVERLAP
};

struct oet_preview_yuv420sp {
    const uint8_t *y;
    size_t y_pitch;
    size_t y_length;
    const uint8_t *uv;
    size_t uv_pitch;
    size_t uv_length;
    uint32_t width;
    uint32_t height;
    enum oet_preview_format format;
};

struct oet_preview_argb1555 {
    uint8_t *pixels;
    size_t pitch;
    size_t length;
    uint32_t width;
    uint32_t height;
};

/* Converts bounded NV12/NV21 input to little-endian ARGB1555 using the
 * BT.601 Y'CbCr-to-RGB matrix. The _FULL formats use JPEG full range; the
 * original formats retain limited range. BT.709 is not accepted.
 * The caller keeps all supplied ranges alive and readable
 * (source) or writable (destination) for the call, keeps source contents
 * immutable for the call, and supplies real storage for every declared length.
 * Source planes must not overlap destination; the adapter rejects overlapping
 * declared ranges. On any error, pixels[0..length) is not modified. */
enum oet_preview_status oet_preview_convert(const struct oet_preview_yuv420sp *source,
                                            const struct oet_preview_argb1555 *destination);

#endif
