#include "oet_preview.h"

#include <limits.h>
#include <stdint.h>

static int multiply_size(size_t left, size_t right, size_t *result)
{
    if (left != 0U && right > SIZE_MAX / left)
        return 0;
    *result = left * right;
    return 1;
}

static enum oet_preview_status pitched_length(size_t pitch, size_t rows,
                                               size_t length, size_t *needed)
{
    if (!multiply_size(pitch, rows, needed))
        return OET_PREVIEW_OVERFLOW;
    return length < *needed ? OET_PREVIEW_TRUNCATED : OET_PREVIEW_OK;
}

static int pointer_range(const void *pointer, size_t length, uintptr_t *begin, uintptr_t *end)
{
    *begin = (uintptr_t)pointer;
    if (length > UINTPTR_MAX - *begin)
        return 0;
    *end = *begin + length;
    return 1;
}

static int ranges_overlap(uintptr_t first_begin, uintptr_t first_end,
                          uintptr_t second_begin, uintptr_t second_end)
{
    return first_begin < second_end && second_begin < first_end;
}

static uint8_t clip_u8(int value)
{
    if (value < 0)
        return 0U;
    if (value > 255)
        return 255U;
    return (uint8_t)value;
}

static uint16_t argb1555(uint8_t y, uint8_t u, uint8_t v, int full)
{
    int c = (int)y - 16;
    int d = (int)u - 128;
    int e = (int)v - 128;
    uint8_t r;
    uint8_t g;
    uint8_t b;

    if (full) {
        c = (int)y * 65536;
        r = clip_u8((c + 91881 * e + 32768) >> 16);
        g = clip_u8((c - 22554 * d - 46802 * e + 32768) >> 16);
        b = clip_u8((c + 116130 * d + 32768) >> 16);
    } else {
        if (c < 0) c = 0;
        r = clip_u8((298 * c + 409 * e + 128) >> 8);
        g = clip_u8((298 * c - 100 * d - 208 * e + 128) >> 8);
        b = clip_u8((298 * c + 516 * d + 128) >> 8);
    }
    return (uint16_t)(0x8000U | ((uint16_t)(r >> 3) << 10) |
                      ((uint16_t)(g >> 3) << 5) | (uint16_t)(b >> 3));
}

static void put_le16(uint8_t *destination, uint16_t value)
{
    destination[0] = (uint8_t)value;
    destination[1] = (uint8_t)(value >> 8);
}

enum oet_preview_status oet_preview_convert(const struct oet_preview_yuv420sp *source,
                                            const struct oet_preview_argb1555 *destination)
{
    enum oet_preview_status status;
    size_t ignored;
    size_t source_width;
    size_t source_height;
    size_t destination_width;
    size_t destination_height;
    size_t source_row_bytes;
    size_t destination_row_bytes;
    uint32_t content_width;
    uint32_t content_height;
    uint32_t left;
    uint32_t top;
    uintptr_t y_begin;
    uintptr_t y_end;
    uintptr_t uv_begin;
    uintptr_t uv_end;
    uintptr_t destination_begin;
    uintptr_t destination_end;

    if (source == NULL || destination == NULL || source->y == NULL || source->uv == NULL ||
        destination->pixels == NULL || source->width == 0U || source->height == 0U ||
        destination->width == 0U || destination->height == 0U ||
        (source->width & 1U) != 0U || (source->height & 1U) != 0U)
        return OET_PREVIEW_INVALID_ARGUMENT;
    if ((unsigned)source->format > OET_PREVIEW_NV21_FULL)
        return OET_PREVIEW_UNSUPPORTED_FORMAT;

    source_width = (size_t)source->width;
    source_height = (size_t)source->height;
    destination_width = (size_t)destination->width;
    destination_height = (size_t)destination->height;
    source_row_bytes = source_width;
    if (!multiply_size(destination_width, 2U, &destination_row_bytes))
        return OET_PREVIEW_OVERFLOW;
    if (source->y_pitch < source_row_bytes || source->uv_pitch < source_row_bytes ||
        destination->pitch < destination_row_bytes)
        return OET_PREVIEW_INVALID_GEOMETRY;
    status = pitched_length(source->y_pitch, source_height, source->y_length, &ignored);
    if (status != OET_PREVIEW_OK)
        return status;
    status = pitched_length(source->uv_pitch, source_height / 2U, source->uv_length, &ignored);
    if (status != OET_PREVIEW_OK)
        return status;
    status = pitched_length(destination->pitch, destination_height, destination->length, &ignored);
    if (status != OET_PREVIEW_OK)
        return status;
    if (!pointer_range(source->y, source->y_length, &y_begin, &y_end) ||
        !pointer_range(source->uv, source->uv_length, &uv_begin, &uv_end) ||
        !pointer_range(destination->pixels, destination->length, &destination_begin, &destination_end))
        return OET_PREVIEW_OVERFLOW;
    if (ranges_overlap(destination_begin, destination_end, y_begin, y_end) ||
        ranges_overlap(destination_begin, destination_end, uv_begin, uv_end))
        return OET_PREVIEW_OVERLAP;

    /* Both products are bounded by uint32_t dimensions, so uint64_t is enough. */
    if ((uint64_t)source->width * destination->height >
        (uint64_t)destination->width * source->height) {
        content_width = destination->width;
        content_height = (uint32_t)(((uint64_t)source->height * destination->width) / source->width);
    } else {
        content_height = destination->height;
        content_width = (uint32_t)(((uint64_t)source->width * destination->height) / source->height);
    }
    if (content_width == 0U)
        content_width = 1U;
    if (content_height == 0U)
        content_height = 1U;
    left = (destination->width - content_width) / 2U;
    top = (destination->height - content_height) / 2U;
    const uint32_t x_step = source->width / content_width;
    const uint32_t x_fraction = source->width % content_width;

    for (uint32_t y = 0U; y < destination->height; ++y) {
        uint8_t *row = destination->pixels + (size_t)y * destination->pitch;
        for (uint32_t x = 0U; x < destination->width; ++x)
            put_le16(row + (size_t)x * 2U, 0x8000U);
    }
    for (uint32_t y = 0U; y < content_height; ++y) {
        uint32_t input_y = (uint32_t)(((uint64_t)y * source->height) / content_height);
        const uint8_t *y_row = source->y + (size_t)input_y * source->y_pitch;
        const uint8_t *uv_row = source->uv + (size_t)(input_y / 2U) * source->uv_pitch;
        uint8_t *out_row = destination->pixels + (size_t)(top + y) * destination->pitch;
        uint32_t input_x = 0;
        uint64_t remainder = 0;
        for (uint32_t x = 0U; x < content_width; ++x) {
            size_t chroma = (size_t)(input_x & ~1U);
            unsigned vu = (unsigned)source->format & 1U;
            uint8_t u = uv_row[chroma + vu];
            uint8_t v = uv_row[chroma + (1U-vu)];
            put_le16(out_row + (size_t)(left + x) * 2U, argb1555(y_row[input_x], u, v, source->format >= OET_PREVIEW_NV12_FULL));
            input_x += x_step;
            remainder += x_fraction;
            if (remainder >= content_width) {
                ++input_x;
                remainder -= content_width;
            }
        }
    }
    return OET_PREVIEW_OK;
}
