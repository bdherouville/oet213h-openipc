#!/usr/bin/env python3
"""Rasterises Montserrat (SIL OFL 1.1, OFL.txt) into oetd's `font=sans` tables: sans.bin.

    python3 make_sans.py <Montserrat[wght].ttf> sans.bin

Upstream: github.com/google/fonts ofl/montserrat/Montserrat[wght].ttf, sha256 below; weight Medium (500).
Format, little endian: b"OETF", u16 sizes; per size: u16 px, u16 line_h, u16 ascent, u16 chars, u32 data
bytes, then one record per char (u16 code point, u16 advance, i16 x, i16 y from the line top, u16 w, u16 h,
u32 data offset), then the data: 4-bit alpha, two pixels a byte (high nibble first), rows back to back.
Sizes up to 64 have the 8x8 font's set (ASCII and Latin-1); 96 and 128 only what a countdown needs.
"""
import hashlib
import struct
import sys

from PIL import Image, ImageDraw, ImageFont

TTF_SHA256 = '0f7b311b2f3279e4eef9b2f968bcdbab6e28f4daeb1f049f4f278a902bcd82f7'
LATIN1 = [chr(c) for c in list(range(0x20, 0x7F)) + list(range(0xA0, 0x100))]  # the 8x8 font's set
DIGITS = list(' 0123456789:!?.,-+%/')
SIZES = ((16, LATIN1), (20, LATIN1), (24, LATIN1), (32, LATIN1), (40, LATIN1), (48, LATIN1), (64, LATIN1),
         (96, DIGITS), (128, DIGITS))


def size_table(ttf, px, chars):
    f = ImageFont.truetype(ttf, px)
    f.set_variation_by_axes([500])
    ascent, descent = f.getmetrics()
    recs, data = [], bytearray()
    for ch in chars:
        adv = round(f.getlength(ch))
        l, t, r, b = f.getbbox(ch)  # relative to the line top (anchor "la")
        w, h = max(r - l, 0), max(b - t, 0)
        nib = []
        if w and h:
            im = Image.new('L', (w, h))
            ImageDraw.Draw(im).text((-l, -t), ch, font=f, fill=255)
            nib = [(v * 15 + 127) // 255 for v in im.tobytes()]
        if len(nib) % 2:
            nib.append(0)
        recs.append(struct.pack('<HHhhHHI', ord(ch), adv, l, t, w, h, len(data)))
        data += bytes(a << 4 | b for a, b in zip(nib[::2], nib[1::2]))
    head = struct.pack('<HHHHI', px, ascent + descent, ascent, len(chars), len(data))
    return head + b''.join(recs) + bytes(data)


def main(ttf, out):
    if hashlib.sha256(open(ttf, 'rb').read()).hexdigest() != TTF_SHA256:
        sys.exit(f'{ttf}: not the pinned Montserrat[wght].ttf')
    blob = b'OETF' + struct.pack('<H', len(SIZES)) + b''.join(size_table(ttf, px, c) for px, c in SIZES)
    open(out, 'wb').write(blob)
    print(f'{out}: {len(blob)} bytes, sizes {[px for px, _ in SIZES]}')


if __name__ == '__main__':
    main(*sys.argv[1:])
