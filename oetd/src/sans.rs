// `font=sans`: Montserrat Medium (SIL OFL 1.1, fonts/OFL.txt), pre-rasterised by fonts/make_sans.py into
// 4-bit alpha glyphs at fixed pixel sizes. Drawn by blending into what is already under the text.
use crate::ui::W;
use std::{collections::BTreeMap, sync::OnceLock};

static BIN: &[u8] = include_bytes!("../fonts/sans.bin");

pub struct Glyph {
    pub adv: usize,
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    data: &'static [u8],
}

pub struct Face {
    pub px: usize,
    pub line_h: usize,
    glyphs: BTreeMap<char, Glyph>,
}

fn faces() -> &'static [Face] {
    static F: OnceLock<Vec<Face>> = OnceLock::new();
    F.get_or_init(|| {
        let u16at = |o: usize| u16::from_le_bytes([BIN[o], BIN[o + 1]]) as usize;
        let u32at = |o: usize| u32::from_le_bytes(BIN[o..o + 4].try_into().unwrap()) as usize;
        assert_eq!(&BIN[..4], b"OETF", "fonts/sans.bin");
        let mut o = 6;
        (0..u16at(4))
            .map(|_| {
                let (px, line_h, n, bytes) = (u16at(o), u16at(o + 2), u16at(o + 6), u32at(o + 8));
                let (recs, data) = (o + 12, o + 12 + n * 16);
                let glyphs = (0..n)
                    .map(|i| {
                        let r = recs + i * 16;
                        let (w, h) = (u16at(r + 8), u16at(r + 10));
                        let off = data + u32at(r + 12);
                        let g = Glyph { adv: u16at(r + 2), x: u16at(r + 4) as i16 as i32, y: u16at(r + 6) as i16 as i32, w, h, data: &BIN[off..off + (w * h).div_ceil(2)] };
                        (char::from_u32(u16at(r) as u32).unwrap(), g)
                    })
                    .collect();
                o = data + bytes;
                Face { px, line_h, glyphs }
            })
            .collect()
    })
}

/// The pixel sizes `font=sans` has.
pub fn sizes() -> Vec<usize> {
    faces().iter().map(|f| f.px).collect()
}

pub fn face(px: usize) -> Option<&'static Face> {
    faces().iter().find(|f| f.px == px)
}

impl Face {
    /// `c`, else `?`, else nothing (96 and 128 px only have digits and a few signs).
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs.get(&c).or_else(|| self.glyphs.get(&'?'))
    }

    pub fn width(&self, s: &str) -> usize {
        s.chars().filter_map(|c| self.glyph(c)).map(|g| g.adv).sum()
    }

    /// Draws `s` with its line top at `y`, blended into `fb`; glyphs past `max_x` are cut.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, fb: &mut [u16], x: usize, y: usize, s: &str, col: u16, max_x: usize, max_y: usize) {
        let mut pen = x as i32;
        for g in s.chars().filter_map(|c| self.glyph(c)) {
            for (n, a) in (0..g.w * g.h).map(|n| (n, g.data[n / 2] >> (4 * (1 - n % 2)) & 15)) {
                let (px, py) = (pen + g.x + (n % g.w) as i32, y as i32 + g.y + (n / g.w) as i32);
                if a == 0 || px < 0 || py < 0 || px as usize >= max_x.min(W) || py as usize >= max_y {
                    continue;
                }
                let d = &mut fb[py as usize * W + px as usize];
                *d = blend(*d, col, a as u16);
            }
            pen += g.adv as i32;
        }
    }
}

/// Pixels and colours: bit 15 set = opaque ARGB1555. Bit 15 clear = translucent: bits 14-12 the alpha in eighths
/// (1-7), bits 11-0 RGB444; 0 = fully transparent. The video band starts at 0, and what is drawn over it ends up
/// opaque or translucent; video.c mixes the translucent pixels into each frame (#6).
pub fn rgba(c: u16) -> (u16, u16, u16, u16) {
    match c {
        _ if c & 0x8000 != 0 => (c >> 10 & 31, c >> 5 & 31, c & 31, 15),
        0 => (0, 0, 0, 0),
        _ => ((c >> 8 & 15) * 31 / 15, (c >> 4 & 15) * 31 / 15, (c & 15) * 31 / 15, (c >> 12 & 7) * 15 / 8),
    }
}

/// RGB555 channels and alpha 0-15 as a pixel (see rgba).
pub fn pack(r: u16, g: u16, b: u16, a: u16) -> u16 {
    match a {
        15.. => 0x8000 | r << 10 | g << 5 | b,
        0 => 0,
        _ => (((a * 8 + 7) / 15).clamp(1, 7) << 12) | ((r * 15 / 31) << 8) | ((g * 15 / 31) << 4) | (b * 15 / 31),
    }
}

/// A colour as an opaque pixel, for what is drawn without blending (8x8 text, the v1 box, ink).
pub fn opaque(c: u16) -> u16 {
    let (r, g, b, _) = rgba(c);
    0x8000 | r << 10 | g << 5 | b
}

/// `col` (with its own alpha) over `bg` at coverage a/15: the "over" operator, per RGB555 channel.
pub fn blend(bg: u16, col: u16, a: u16) -> u16 {
    if bg & col & 0x8000 != 0 {
        // Opaque on opaque, the common case (text and corners on a background).
        let ch = |s: u16| (((col >> s & 31) * a + (bg >> s & 31) * (15 - a) + 7) / 15) << s;
        return 0x8000 | ch(10) | ch(5) | ch(0);
    }
    let (cr, cg, cb, ca) = rgba(col);
    let a = ca * a / 15;
    if a == 0 {
        return bg;
    }
    let (br, bgr, bb, ba) = rgba(bg);
    let keep = ba * (15 - a) / 15; // what shows of the background
    let out = a + keep;
    let ch = |c: u16, d: u16| (c * a + d * keep + out / 2) / out;
    pack(ch(cr, br), ch(cg, bgr), ch(cb, bb), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_and_blend() {
        assert_eq!(sizes(), [16, 20, 24, 32, 40, 48, 64, 96, 128]);
        let f = face(24).unwrap();
        assert!(f.width("Bonjour") > f.width("jour") && f.width("é") > 0);
        assert!(face(96).unwrap().glyph('3').is_some() && face(96).unwrap().width("A") == face(96).unwrap().width("?"));
        let (white, black) = (0xffff, 0x8000);
        assert_eq!((blend(black, white, 15), blend(black, white, 0)), (white, black));
        assert_eq!(blend(black, white, 8) & 31, 17); // (31 * 8 + 7) / 15
        // Over the transparent video band: translucent in eighths, opaque at full coverage.
        assert_eq!((blend(0, white, 15), blend(0, white, 0)), (white, 0));
        assert_eq!(rgba(blend(0, white, 8)), (31, 31, 31, 7));
        let veil = pack(0, 0, 0, 7); // black at 7/15
        assert_eq!(rgba(blend(white, veil, 15)), (17, 17, 17, 15), "a veil over white darkens it, opaque");
        assert_eq!(rgba(blend(0, veil, 15)).3, 7, "over nothing it stays a veil (alpha kept in eighths: 4/8)");
        assert_eq!(opaque(veil), 0x8000);
        for c in [0xffffu16, 0x8000, 0x801f, pack(31, 0, 0, 10)] {
            assert_eq!(pack(rgba(c).0, rgba(c).1, rgba(c).2, rgba(c).3), c, "{c:04x} round trips");
        }
        let mut fb = vec![black; W * 100];
        f.draw(&mut fb, 10, 10, "Hé", white, W, 100);
        assert!(fb.contains(&white) && fb.iter().any(|p| *p != white && *p != black), "solid and anti-aliased pixels");
    }
}
