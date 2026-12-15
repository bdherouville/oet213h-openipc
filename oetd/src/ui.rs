// Painter on a 600x1024 ARGB1555 buffer (bit 15 = opaque). It draws a `Layout`; the camera band,
// which video.c writes 30 times per second, is left transparent (0) under the widgets, and what they
// draw there is the overlay video.c puts over each frame.
use crate::layout::{Align, Ctx, Font, Kind, Layout, Text};

pub const W: usize = 600;
pub const H: usize = 1024;
const GAP: usize = 2; // a tile is inset by this much on every side of its cell

pub const fn rgb555(r: u16, g: u16, b: u16) -> u16 {
    0x8000 | (r >> 3) << 10 | (g >> 3) << 5 | (b >> 3)
}
const IDLE: u16 = rgb555(26, 30, 40);
const RECENT: u16 = rgb555(14, 92, 68);
const BORDER: u16 = rgb555(52, 58, 72);
const BORDER_RECENT: u16 = rgb555(80, 230, 170);
const TITLE: u16 = rgb555(130, 140, 156);
const TITLE_RECENT: u16 = rgb555(190, 245, 225);
const VALUE: u16 = rgb555(255, 255, 255);

/// What the painter needs from the running daemon.
pub struct Live<'a> {
    /// Tile text of an id, and whether it changed in the last 1.5 s.
    pub tile: &'a dyn Fn(&str) -> (String, bool),
    /// `get <id>` JSON.
    pub get: &'a dyn Fn(&str) -> Option<String>,
    /// Index of a button tapped in the last 150 ms.
    pub flash: Option<usize>,
    /// The page shown and the apps' variables.
    pub ctx: &'a Ctx,
}

/// Halfway between `c` and `bg` (keeping the alpha of `c`): how a disabled widget is drawn.
fn dim(c: u16, bg: u16) -> u16 {
    let ((r, g, b, a), (br, bgr, bb, _)) = (crate::sans::rgba(c), crate::sans::rgba(bg));
    crate::sans::pack((r + br) / 2, (g + bgr) / 2, (b + bb) / 2, a)
}


/// Draws `s` with the 8x8 font enlarged `k` times; clips at `max_x`.
fn text(fb: &mut [u16], x: usize, y: usize, s: &str, k: usize, col: u16, max_x: usize) {
    let col = crate::sans::opaque(col); // the 8x8 font has no anti-aliasing to blend
    for (n, c) in s.chars().enumerate() {
        let gx = x + n * 8 * k;
        if gx + 8 * k > max_x {
            break;
        }
        for (row, bits) in crate::font::glyph(c).iter().enumerate() {
            for bit in 0..8 {
                if bits >> bit & 1 == 1 {
                    for (dx, dy) in (0..k * k).map(|n| (n % k, n / k)) {
                        fb[(y + row * k + dy) * W + gx + bit * k + dx] = col;
                    }
                }
            }
        }
    }
}

/// A rounded box with a 1 px border: the tile and button look.
fn boxed(fb: &mut [u16], ox: usize, oy: usize, w: usize, h: usize, bg: u16, border: u16) {
    let (bg, border) = (crate::sans::opaque(bg), crate::sans::opaque(border)); // translucency needs `radius`
    for y in 0..h {
        for x in 0..w {
            let (ex, ey) = (x.min(w - 1 - x), y.min(h - 1 - y));
            if ex + ey < 3 {
                continue; // rounded corner: leave the background
            }
            fb[(oy + y) * W + ox + x] = if ex == 0 || ey == 0 || ex + ey == 3 { border } else { bg };
        }
    }
}

/// `s` cut into lines no wider than `w`: at the `\n`s, then between words; a word wider than `w` alone is cut.
fn wrap(s: &str, w: usize, width: &dyn Fn(&str) -> usize) -> Vec<String> {
    let mut lines = vec![];
    for para in s.split('\n') {
        let mut cur = String::new();
        for word in para.split(' ') {
            let joined = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if width(&joined) <= w {
                cur = joined;
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            cur = word.to_string();
            while width(&cur) > w && cur.chars().count() > 1 {
                let fit = (1..cur.chars().count()).rev().find(|&n| width(&cur.chars().take(n).collect::<String>()) <= w).unwrap_or(1);
                lines.push(cur.chars().take(fit).collect());
                cur = cur.chars().skip(fit).collect();
            }
        }
        lines.push(cur);
    }
    lines
}

/// What `render` reads from the page and the variables: each visible widget with its enabled and checked
/// state and its text after `{var}` substitution. Equal views draw the same screen, so setting a variable that
/// nothing visible uses costs no redraw (#12).
pub type View = (Option<usize>, Vec<(usize, bool, bool, String)>);
pub fn view(l: &Layout, c: &Ctx) -> View {
    let visible = l.widgets.iter().enumerate().filter(|(i, _)| l.visible(*i, c));
    (c.page, visible.map(|(i, w)| {
        let t = match &w.kind {
            Kind::Label(t) | Kind::Button { text: t, .. } => c.subst(&t.text),
            _ => String::new(),
        };
        (i, c.truth(&w.enabled, true), c.truth(&w.checked, false), t)
    }).collect())
}

/// Points per stroke of every ink, as far as the screen shows them.
pub type InkSeen = std::collections::BTreeMap<String, Vec<usize>>;

/// The visible inks of the page of `c`, by layout index.
fn inks<'a>(l: &'a Layout, c: &'a Ctx) -> impl Iterator<Item = (usize, &'a crate::layout::Widget, &'a str)> {
    l.widgets.iter().enumerate().filter(move |(i, _)| l.visible(*i, c)).filter_map(|(i, w)| match &w.kind {
        Kind::Ink { name, .. } => Some((i, w, name.as_str())),
        _ => None,
    })
}

/// What the inks hold now: taken before a full render, so a point that lands during it is drawn twice, never lost.
pub fn ink_seen(l: &Layout, c: &Ctx) -> InkSeen {
    inks(l, c).map(|(_, _, n)| (n.to_string(), crate::layout::ink(n, false, |i| i.strokes.iter().map(|s| s.2.len()).collect()))).collect()
}

/// While a finger draws, only the new segments go onto `fb` (a full render redraws the photo, the bars and every
/// stroke for each touch report). None when that is not enough: a stroke was undone or cleared, or a new
/// segment passes under a widget drawn after its ink (a bar, a button) or over the video band.
pub fn ink_delta(fb: &mut [u16], l: &Layout, c: &Ctx, seen: &InkSeen) -> Option<InkSeen> {
    let mut todo = vec![]; // (ink box, colour, width, points from the last drawn one)
    let mut now = InkSeen::new();
    for (i, w, name) in inks(l, c) {
        let strokes = crate::layout::ink(name, false, |k| k.strokes.clone());
        let old = seen.get(name).map_or(&[][..], |v| v.as_slice());
        if strokes.len() < old.len() || strokes.iter().zip(old).any(|(s, n)| s.2.len() < *n) {
            return None;
        }
        for (j, (col, width, pts)) in strokes.iter().enumerate() {
            let from = old.get(j).map_or(0, |n| n.saturating_sub(1));
            if pts.len() <= from + (old.get(j).is_some() as usize) {
                continue; // nothing new in this stroke
            }
            let part = &pts[from..];
            let r = *width as i32 / 2 + 1;
            let (x0, x1) = (part.iter().map(|p| p.0).min()? - r + w.x as i32, part.iter().map(|p| p.0).max()? + r + w.x as i32);
            let (y0, y1) = (part.iter().map(|p| p.1).min()? - r + w.y as i32, part.iter().map(|p| p.1).max()? + r + w.y as i32);
            let hits = |(x, y, ww, hh): (usize, usize, usize, usize)| x0 < (x + ww) as i32 && (x as i32) < x1 && y0 < (y + hh) as i32 && (y as i32) < y1;
            if l.video_at(c).is_some_and(hits) || l.widgets.iter().enumerate().skip(i + 1).any(|(k, o)| l.visible(k, c) && hits((o.x, o.y, o.w, o.h))) {
                return None;
            }
            todo.push(((w.x, w.y, w.w, w.h), *col, *width, part.to_vec()));
        }
        now.insert(name.to_string(), strokes.iter().map(|s| s.2.len()).collect());
    }
    for (b, col, width, pts) in todo {
        stroke(fb, b, &pts, col, width);
    }
    Some(now)
}

/// A polyline in box coordinates, `width` px thick with round ends, cut at the box (x, y, w, h).
fn stroke(fb: &mut [u16], (x, y, w, h): (usize, usize, usize, usize), pts: &[(i32, i32)], col: u16, width: usize) {
    let (r, col) = (width as i32 / 2, crate::sans::opaque(col));
    let mut dot = |cx: i32, cy: i32| {
        for dy in -r..=r {
            for dx in -r..=r {
                let (px, py) = (cx + dx, cy + dy);
                if dx * dx + dy * dy <= r * r + r && px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                    fb[(y + py as usize) * W + x + px as usize] = col;
                }
            }
        }
    };
    let pairs = pts.windows(2).map(|s| (s[0], s[1])).chain(pts.first().filter(|_| pts.len() == 1).map(|&p| (p, p)));
    for ((x0, y0), (x1, y1)) in pairs {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for t in 0..=n {
            dot(x0 + (x1 - x0) * t / n, y0 + (y1 - y0) * t / n);
        }
    }
}

/// How much of the pixel at (px, py) lies inside the box (x, y, w, h) with corner radius `rad`, 0..=1.
/// Only the corner squares are anti-aliased; with `rad` 0 the box is exact pixels.
/// As alpha 0..=15, in integers: armv7-unknown-linux-gnueabi uses software floating point, where f32 and sqrt
/// are library calls (the f32 version made one page cost seconds on the board).
fn coverage(px: usize, py: usize, (x, y, w, h): (usize, usize, usize, usize), rad: usize) -> u16 {
    if px < x || py < y || px >= x + w || py >= y + h {
        return 0;
    }
    // In 1/16 px, sampled at the pixel centre.
    let (r, sx, sy) = (16 * rad as i64, 16 * px as i64 + 8, 16 * py as i64 + 8);
    let dx = (16 * x as i64 + r - sx).max(sx - 16 * (x + w) as i64 + r).max(0);
    let dy = (16 * y as i64 + r - sy).max(sy - 16 * (y + h) as i64 + r).max(0);
    if dx == 0 || dy == 0 {
        return 15;
    }
    ((r + 8 - (dx * dx + dy * dy).isqrt()) * 15 / 16).clamp(0, 15) as u16
}

/// A box with anti-aliased round corners: `fill` inside the border, `border` `bw` px wide (None = not drawn).
fn rounded(fb: &mut [u16], b: (usize, usize, usize, usize), rad: usize, bw: usize, fill: Option<u16>, border: Option<u16>) {
    let (x, y, w, h) = b;
    let inner = (x + bw, y + bw, w - 2 * bw, h - 2 * bw);
    let aa = |fb: &mut [u16], px: usize, py: usize| {
        let (outer, inside) = (coverage(px, py, b, rad), coverage(px, py, inner, rad.saturating_sub(bw)));
        let d = &mut fb[py * W + px];
        match (border, fill) {
            // The border on the ring only: under a translucent fill it would show through.
            (Some(bc), Some(fc)) => *d = crate::sans::blend(crate::sans::blend(*d, bc, outer.saturating_sub(inside)), fc, inside),
            (Some(bc), None) => *d = crate::sans::blend(*d, bc, outer.saturating_sub(inside)),
            (None, Some(fc)) => *d = crate::sans::blend(*d, fc, outer),
            (None, None) => {}
        }
    };
    // Only the corner squares are anti-aliased; everything else is runs of one colour (the coverage there is
    // exactly 0 or 1), filled a row slice at a time.
    let c = rad.max(bw);
    let run = |fb: &mut [u16], py: usize, a: usize, z: usize, col: Option<u16>| {
        match (col, a < z) {
            (Some(col), true) if col & 0x8000 != 0 => fb[py * W + a..py * W + z].fill(col),
            (Some(col), true) => fb[py * W + a..py * W + z].iter_mut().for_each(|d| *d = crate::sans::blend(*d, col, 15)),
            _ => {}
        }
    };
    for py in y..y + h {
        let edge = py < y + bw || py >= y + h - bw; // a top or bottom border row
        let corner = py < y + c || py >= y + h - c;
        let (l, r) = if corner { (x + c, x + w - c) } else { (x, x + w) };
        if corner {
            (x..l).chain(r..x + w).for_each(|px| aa(fb, px, py));
        }
        if edge {
            run(fb, py, l, r, border.or(fill));
        } else {
            run(fb, py, l, x + bw, border.or(fill));
            run(fb, py, (x + w - bw).max(l), r, border.or(fill));
            run(fb, py, (x + bw).max(l), (x + w - bw).min(r), fill);
        }
    }
}

/// Wrapped, aligned text inside (x, y, w, h); `middle` centres it vertically.
fn block(fb: &mut [u16], (x, y, w, h): (usize, usize, usize, usize), t: &Text, s: &str, middle: bool) {
    let k = t.size;
    let face = (t.font == Font::Sans).then(|| crate::sans::face(t.size).expect("checked by the parser"));
    // Line pitch, inked height of a line, and the width of a string.
    #[allow(clippy::type_complexity)]
    let (lh, ink, width): (usize, usize, Box<dyn Fn(&str) -> usize>) = match face {
        None => (10 * k, 8 * k, Box::new(move |s: &str| s.chars().count() * 8 * k)),
        Some(f) => (f.line_h, f.line_h, Box::new(move |s: &str| f.width(s))),
    };
    let mut lines = wrap(s, w, &*width);
    lines.truncate((h / lh).max(1));
    let top = if middle { y + h.saturating_sub(lines.len() * lh - (lh - ink)) / 2 } else { y };
    for (n, l) in lines.iter().enumerate() {
        let (ly, lw) = (top + n * lh, width(l));
        if ly + ink > y + h && n > 0 {
            break;
        }
        let lx = match t.align {
            Align::Left => x,
            Align::Center => x + w.saturating_sub(lw) / 2,
            Align::Right => x + w.saturating_sub(lw),
        };
        match face {
            None if ly + 8 * k <= y + h => text(fb, lx, ly, l, k, t.color, x + w),
            None => {}
            Some(f) => f.draw(fb, lx, ly, l, t.color, x + w, y + h),
        }
    }
}

/// A red line across the bottom of the screen, over everything: a rejected layout file.
pub fn banner(fb: &mut [u16], msg: &str) {
    for y in H - 20..H {
        fb[y * W..(y + 1) * W].fill(rgb555(200, 30, 30));
    }
    text(fb, 4, H - 14, msg, 1, VALUE, W - 4);
}

/// Fills the screen with the background and the video band with 0, then draws the widgets in file order.
pub fn render(fb: &mut [u16], l: &Layout, live: &Live) {
    render_rows(fb, l, live, 0..H);
}

/// The rows a change of view repaints: those of the widgets that appeared, went or changed, and of the
/// button whose tap flash started or ended. None when that is nothing.
pub fn dirty(l: &Layout, old: &View, new: &View, flash: [Option<usize>; 2]) -> Option<std::ops::Range<usize>> {
    let changed = old.1.iter().filter(|e| !new.1.contains(e)).chain(new.1.iter().filter(|e| !old.1.contains(e))).map(|e| e.0);
    let ys = changed.chain(flash.into_iter().flatten()).filter_map(|i| l.widgets.get(i).map(|w| (w.y, w.y + w.h)));
    ys.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).map(|(a, b)| a..b.min(H))
}

/// `render` limited to `rows`: they are cleared and every widget that crosses them is drawn again, so pixels
/// outside `rows` are garbage (a translucent widget blended twice) and are the caller's to discard (#12).
pub fn render_rows(fb: &mut [u16], l: &Layout, live: &Live, rows: std::ops::Range<usize>) {
    assert!(fb.len() >= W * H);
    let c = live.ctx;
    fb[rows.start * W..rows.end * W].fill(crate::sans::opaque(l.bg));
    if let Some((vx, vy, vw, vh)) = l.video_at(c) {
        for y in vy.max(rows.start)..(vy + vh).min(rows.end) {
            fb[y * W + vx..y * W + vx + vw].fill(0);
        }
    }
    for (i, wd) in l.widgets.iter().enumerate() {
        if !l.visible(i, c) || wd.y >= rows.end || wd.y + wd.h <= rows.start {
            continue;
        }
        let r = (wd.x, wd.y, wd.w, wd.h);
        let off = !c.truth(&wd.enabled, true);
        match &wd.kind {
            Kind::Tile { id, title } => {
                let (value, recent) = (live.tile)(id);
                let (ox, oy, w, h) = (wd.x + GAP, wd.y + GAP, wd.w - 2 * GAP, wd.h - 2 * GAP);
                let (bg, border, tc) = if recent { (RECENT, BORDER_RECENT, TITLE_RECENT) } else { (IDLE, BORDER, TITLE) };
                boxed(fb, ox, oy, w, h, bg, border);
                let max_x = ox + w - 6;
                text(fb, ox + 6, oy + 6, title, 1, tc, max_x);
                for (n, line) in value.lines().take(4).enumerate() {
                    // x2 when the line fits, else x1
                    let k = if 6 + line.chars().count() * 16 <= w - 6 { 2 } else { 1 };
                    let y = oy + 22 + n * 20;
                    if y + 8 * k <= oy + h {
                        text(fb, ox + 6, y, line, k, VALUE, max_x);
                    }
                }
            }
            Kind::Value { id, field, text: t } => {
                let v = (live.get)(id).and_then(|j| crate::layout::json_field(&j, field)).unwrap_or_else(|| "-".into());
                block(fb, r, t, &v, false);
            }
            Kind::Label(t) => block(fb, r, t, &c.subst(&t.text), false),
            Kind::Button { text: t, bg, border, radius, border_w, on } => {
                let lit = live.flash == Some(i) || c.truth(&wd.checked, false);
                let (mut bg, mut border, mut col) =
                    if lit { (on.0.unwrap_or(RECENT), on.1.unwrap_or(BORDER_RECENT), on.2.unwrap_or(t.color)) } else { (*bg, *border, t.color) };
                if off {
                    (bg, border, col) = (dim(bg, l.bg), dim(border, l.bg), dim(col, l.bg));
                }
                match radius {
                    None => boxed(fb, wd.x, wd.y, wd.w, wd.h, bg, border),
                    Some(rad) => rounded(fb, r, *rad, *border_w, Some(bg), Some(border)),
                }
                let t = Text { text: c.subst(&t.text), color: col, ..*t };
                block(fb, (wd.x + 4, wd.y + 2, wd.w - 8, wd.h - 4), &t, &t.text, true);
            }
            Kind::Ink { name, .. } => crate::layout::ink(name, false, |i| {
                for (col, width, pts) in &i.strokes {
                    stroke(fb, r, pts, *col, *width);
                }
            }),
            Kind::Rect { fill, border, border_w, radius } => rounded(fb, r, *radius, *border_w, *fill, *border),
            Kind::Image { name, w, px } => {
                let ram = crate::layout::ram_image(name);
                let (iw, px) = match (&ram, px) {
                    (Some(i), _) => (i.0, &i.2),
                    (None, Some(px)) => (*w, px),
                    (None, None) => continue, // a slot the app has not filled yet
                };
                for (n, p) in px.iter().enumerate() {
                    let (x, y) = (n % iw, n / iw);
                    if y >= wd.h {
                        break;
                    }
                    if x < wd.w && p & 0x8000 != 0 {
                        fb[(wd.y + y) * W + wd.x + x] = *p;
                    }
                }
            }
        }
    }
}

// The static painter that `default.ui` replaced, kept to prove the new one draws the same pixels.
#[cfg(test)]
mod legacy {
    use super::*;
    pub const VIDEO: (usize, usize, usize, usize) = (131, 0, 338, 600);
    pub const SIDE_W: usize = 131;
    pub const SIDE_H: usize = 120;
    pub const ROW_H: usize = 84;
    pub const TILES: usize = 15;
    pub const BG: u16 = rgb555(8, 10, 14);

    pub struct Tile<'a> {
        pub title: &'a str,
        pub value: &'a str,
        pub recent: bool,
    }
    
    /// Cell (x, y, w, h) of tile `i`, before the gap.
    pub fn rect(i: usize) -> (usize, usize, usize, usize) {
        match i {
            0..=4 => (0, i * SIDE_H, SIDE_W, SIDE_H),
            5..=9 => (VIDEO.0 + VIDEO.2, (i - 5) * SIDE_H, SIDE_W, SIDE_H),
            _ => (0, VIDEO.3 + (i - 10) * ROW_H, W, ROW_H),
        }
    }
    
    /// Tile index under a touch, None over the video or outside the screen.
    pub fn hit(x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= W as i32 || y >= (VIDEO.3 + 5 * ROW_H) as i32 {
            return None;
        }
        let (x, y) = (x as usize, y as usize);
        if y >= VIDEO.3 {
            return Some(10 + (y - VIDEO.3) / ROW_H);
        }
        match x {
            _ if x < SIDE_W => Some(y / SIDE_H),
            _ if x >= VIDEO.0 + VIDEO.2 => Some(5 + y / SIDE_H),
            _ => None,
        }
    }
    
    /// Fills everything but the video, then draws the tiles.
    pub fn draw(fb: &mut [u16], tiles: &[Tile]) {
        assert!(fb.len() >= W * H);
        let (vx, vy, vw, vh) = VIDEO;
        for y in 0..H {
            for x in 0..W {
                if !(x >= vx && x < vx + vw && y >= vy && y < vy + vh) {
                    fb[y * W + x] = BG;
                }
            }
        }
        for (i, t) in tiles.iter().take(TILES).enumerate() {
            let (cx, cy, cw, ch) = rect(i);
            let (ox, oy, w, h) = (cx + GAP, cy + GAP, cw - 2 * GAP, ch - 2 * GAP);
            let (bg, border, title) = if t.recent { (RECENT, BORDER_RECENT, TITLE_RECENT) } else { (IDLE, BORDER, TITLE) };
            for y in 0..h {
                for x in 0..w {
                    let (ex, ey) = (x.min(w - 1 - x), y.min(h - 1 - y));
                    if ex + ey < 3 {
                        continue; // rounded corner: leave the background
                    }
                    fb[(oy + y) * W + ox + x] = if ex == 0 || ey == 0 || ex + ey == 3 { border } else { bg };
                }
            }
            let max_x = ox + w - 6;
            text(fb, ox + 6, oy + 6, t.title, 1, title, max_x);
            for (n, line) in t.value.lines().take(4).enumerate() {
                // x2 when the line fits, else x1: nothing is cut off for the texts we publish
                let k = if 6 + line.chars().count() * 16 <= w - 6 { 2 } else { 1 };
                let y = oy + 22 + n * 20;
                if y + 8 * k <= oy + h {
                    text(fb, ox + 6, y, line, k, VALUE, max_x);
                }
            }
        }
    }
    
    
}

#[cfg(test)]
mod tests {
    use super::{legacy, *};
    use crate::layout::{builtin, parse};

    const IDS: [&str; 15] = crate::backend::IDS;

    fn texts(n: usize) -> Vec<(String, bool)> {
        IDS.iter().enumerate().map(|(i, id)| (format!("{id} {n}\nline two {i}\nthree\nfour"), (i + n).is_multiple_of(3))).collect()
    }

    #[test]
    fn builtin_draws_the_same_pixels_as_the_old_painter() {
        let l = builtin();
        for n in 0..3 {
            let t = texts(n);
            let (mut old, mut new) = (vec![0x1234u16; W * H], vec![0x1234u16; W * H]);
            let tiles: Vec<legacy::Tile> = IDS.iter().zip(&t).map(|(id, (v, r))| legacy::Tile { title: id, value: v, recent: *r }).collect();
            legacy::draw(&mut old, &tiles);
            let (vx, vy, vw, vh) = legacy::VIDEO;
            (vy..vy + vh).for_each(|y| old[y * W + vx..y * W + vx + vw].fill(0)); // the band is transparent now
            let tile = |id: &str| t[IDS.iter().position(|i| *i == id).unwrap()].clone();
            render(&mut new, &l, &Live { tile: &tile, get: &|_| None, flash: None, ctx: &Ctx::default() });
            assert!(old == new, "pixels differ for sample {n}");
        }
    }

    #[test]
    fn builtin_taps_match_the_old_tiles() {
        let l = builtin();
        let tapped = ["camera", "display", "status-led", "buzzer", "speaker", "lights", "backlight"];
        for y in (0..1030).step_by(7) {
            for x in (-3..605).step_by(5) {
                let old = legacy::hit(x, y).filter(|i| tapped.contains(&IDS[*i]));
                assert_eq!(l.hit(x, y).map(|h| h.0), old, "at {x},{y}");
            }
        }
    }

    #[test]
    fn pages_variables_and_states() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ui/ok/pages.conf")).unwrap();
        let l = crate::layout::parse(&src, &crate::layout::ids(), &|_| None).unwrap();
        let draw = |c: &Ctx| {
            let mut fb = vec![0u16; W * H];
            render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: c });
            fb
        };
        let mut c = l.first();
        let bg = rgb555(26, 30, 40); // the default button bg, #1a1e28
        let at = |fb: &[u16]| fb[850 * W + 70]; // inside the ring button, left of its text
        assert_eq!(at(&draw(&c)), dim(bg, l.bg), "ring_ok unset: disabled, drawn dimmed");
        c.vars.insert("ring_ok".into(), "1".into());
        assert_eq!(at(&draw(&c)), bg);
        c.vars.insert("ringing".into(), "1".into());
        assert_eq!(at(&draw(&c)), RECENT, "checked");
        let more = Ctx { page: Some(1), ..c.clone() };
        assert_eq!(at(&draw(&more)), l.bg, "the ring button is not on page more");
        // {name} reaches the screen: two names draw two different labels.
        c.vars.insert("name".into(), "Ana".into());
        let a = draw(&c);
        c.vars.insert("name".into(), "Bob".into());
        assert_ne!(a[100 * W..160 * W], draw(&c)[100 * W..160 * W]);
    }

    #[test]
    fn widgets() {
        let ids = ["temp", "lights"];
        let mut img = vec![2, 0, 0, 0, 1, 0, 0, 0];
        img.extend([0x1f, 0x80, 0x00, 0x00]); // one opaque blue pixel, one transparent
        let src = "oetd-ui 1\nscreen bg=#000000\nvideo none\n\
                   label x=0 y=0 w=600 h=40 text=\"é\" size=2 align=right\n\
                   value id=temp field=celsius x=0 y=100 w=600 h=20 size=1\n\
                   button x=0 y=200 w=100 h=40 text=go tap=\"set lights cycle\"\n\
                   rect x=0 y=300 w=10 h=10 color=#ff0000\nimage x=0 y=400 name=dot\n";
        let l = parse(src, &ids, &|n| (n == "dot").then(|| crate::layout::decode_image(&img).unwrap())).unwrap();
        let mut fb = vec![0x1234u16; W * H];
        let get = |id: &str| (id == "temp").then(|| "{\"celsius\":47}".to_string());
        render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &get, flash: Some(2), ctx: &Ctx::default() });
        assert!(!fb.contains(&0x1234), "video none: every pixel is drawn");
        assert!(fb[..40 * W].iter().enumerate().any(|(i, p)| *p == VALUE && i % W >= 584), "right-aligned label");
        assert!(fb[100 * W..108 * W].iter().filter(|p| **p == VALUE).count() > 10, "value 47");
        assert_eq!(fb[220 * W + 50], RECENT, "flashed button");
        assert_eq!(fb[305 * W + 5], 0x8000 | 31 << 10);
        assert_eq!((fb[400 * W], fb[400 * W + 1]), (0x801f, 0x8000), "image: transparent pixel keeps the background");
    }

    #[test]
    fn page_video_overlays_and_run_time_images() {
        let _screen = crate::layout::TEST_SCREEN.lock().unwrap(); // run-time images are global too
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ui/ok/photobooth.conf")).unwrap();
        let l = parse(&src, &crate::layout::ids(), &|_| None).unwrap();
        let page = |p: usize, vars: &[(&str, &str)]| Ctx { page: Some(p), vars: vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
        assert_eq!(l.video_at(&page(0, &[])), None);
        assert_eq!(l.video_at(&page(1, &[])), Some((50, 0, 500, 888)));
        let draw = |c: &Ctx| {
            let mut fb = vec![0x1234u16; W * H];
            render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: c });
            fb
        };
        let fb = draw(&page(1, &[]));
        assert!(fb[..888 * W].iter().enumerate().all(|(i, p)| (*p == 0) == (50..550).contains(&(i % W))), "band transparent, bg around it");
        let fb = draw(&page(1, &[("count", "3")]));
        assert!(fb[380 * W..508 * W].contains(&VALUE), "size 8 countdown drawn over the band");
        let fb = draw(&page(1, &[("flash", "1")]));
        assert!((0..888).all(|y| fb[y * W + 50..y * W + 550].iter().all(|p| *p == 0xffff)), "flash: the band is all overlay");
        // An image slot draws nothing until the app sends it, then the app's pixels, cut to the widget.
        assert_eq!(draw(&page(2, &[]))[97], l.bg);
        crate::layout::set_ram_image("photo", Some((500, 1, vec![0x801f; 500]))).unwrap();
        let fb = draw(&page(2, &[]));
        assert_eq!((fb[97], fb[97 + 404], fb[97 + 405], fb[W + 97]), (0x801f, 0x801f, l.bg, l.bg));
        crate::layout::set_ram_image("photo", None).unwrap();
        assert!(crate::layout::set_ram_image("big", Some((600, 1024, vec![0; 600 * 1024 * 14]))).unwrap_err().contains("over 16 MiB"));
    }

    #[test]
    fn word_wrap_and_sans() {
        let mono = |s: &str| s.chars().count() * 8;
        assert_eq!(wrap("Bonjour à tous les amis", 80, &mono), ["Bonjour à", "tous les", "amis"]);
        assert_eq!(wrap("abcdefghijklmnop\n\nx", 64, &mono), ["abcdefgh", "ijklmnop", "", "x"]);
        assert_eq!(wrap("", 64, &mono), [""]);
        let src = "oetd-ui 1\nvideo none\nlabel x=0 y=0 w=600 h=200 text=\"Événement d'été\" font=sans size=48 align=center\n";
        let l = parse(src, &[], &|_| None).unwrap();
        let mut fb = vec![0u16; W * H];
        render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &Ctx::default() });
        let row: Vec<u16> = fb[..200 * W].to_vec();
        assert!(row.contains(&VALUE) && row.iter().any(|p| *p != VALUE && *p != l.bg), "white glyphs with blended edges");
        assert!(parse(&src.replace("size=48", "size=30"), &[], &|_| None).unwrap_err().1.contains("font=sans has"));
        assert!(parse(&src.replace("font=sans", "font=serif"), &[], &|_| None).unwrap_err().1.contains("expected mono or sans"));
    }

    #[test]
    fn rounded_outlined_and_themed() {
        let src = "oetd-ui 1\nscreen bg=#000000\nvideo none\n\
                   rect x=0 y=0 w=100 h=60 color=#ffffff radius=20\n\
                   rect x=200 y=0 w=100 h=60 border=#ff0000 border_w=3 radius=10\n\
                   button x=0 y=100 w=200 h=80 text=Go tap=\"event go\" radius=24 border_w=2 bg=#202020 border=#e8b54b checked_bg=#e8b54b checked_color=#000000 align=center checked=sel\n";
        let l = parse(src, &[], &|_| None).unwrap();
        let draw = |c: &Ctx| {
            let mut fb = vec![0x1234u16; W * H];
            render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: c });
            fb
        };
        let fb = draw(&Ctx::default());
        let (white, black, red) = (0xffff, l.bg, 0x8000 | 31 << 10);
        assert_eq!((fb[0], fb[30 * W + 50], fb[30 * W]), (black, white, white), "corner outside, centre and edge inside");
        assert!(![black, white].contains(&fb[3 * W + 8]), "anti-aliased corner pixel: {:04x}", fb[3 * W + 8]);
        assert_eq!((fb[30 * W + 201], fb[30 * W + 250]), (red, black), "outline: border drawn, inside untouched");
        let gold = rgb555(0xe8, 0xb5, 0x4b);
        assert_eq!(fb[140 * W + 20], rgb555(0x20, 0x20, 0x20));
        let mut on = Ctx::default();
        on.vars.insert("sel".into(), "1".into());
        assert_eq!(draw(&on)[140 * W + 20], gold, "checked uses checked_bg, not the platform green");
        assert!(parse(&src.replace("radius=20", "radius=31"), &[], &|_| None).unwrap_err().1.contains("over half of 100x60"));
        assert!(parse("oetd-ui 1\nrect x=0 y=0 w=9 h=9\n", &[], &|_| None).unwrap_err().1.contains("missing color"));
    }

    /// `cargo test --release -- --ignored --nocapture render_cost`: time a 200-widget page by feature.
    #[test]
    #[ignore]
    fn render_cost() {
        let mut src = String::from("oetd-ui 1\nscreen bg=#14101c\nvideo none\npage p\n");
        for i in 0..50 {
            let y = (i % 8) * 120 + 10;
            src += &format!("rect x=24 y={} w=552 h=100 color=#07060a radius=16\n", y + 6);
            src += &format!("button x=24 y={y} w=552 h=100 text=\"Choice {i}\" font=sans size=32 align=center radius=16 border_w=2 bg=#382b22 border=#a79bb4 tap=\"event e{i}\"\n");
            src += &format!("label x=32 y={} w=536 h=40 text=\"Un texte assez long pour passer à la ligne {i}\" font=sans size=24 align=center\n", y + 30);
            src += &format!("rect x=0 y={} w=600 h=3 color=#8c6420\n", y + 104);
        }
        let ids: [&str; 0] = [];
        for (name, s) in [("all", src.clone()), ("no radius", src.replace(" radius=16", "")), ("no sans", src.replace(" font=sans size=32", "").replace(" font=sans size=24", "")), ("neither", src.replace(" radius=16", "").replace(" font=sans size=32", "").replace(" font=sans size=24", ""))] {
            let l = parse(&s, &ids, &|_| None).unwrap();
            let mut fb = vec![0u16; W * H];
            let c = l.first();
            let t = std::time::Instant::now();
            for _ in 0..10 {
                render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &c });
            }
            println!("{name:10} {:?} per render", t.elapsed() / 10);
        }
        // The photobooth's draw page: a full-screen photo, ink over it with 600 points drawn, translucent bars.
        let draw = "oetd-ui 1\nvideo none\npage draw\nimage name=bench-canvas x=12 y=0 w=576 h=1024\n\
                    ink name=bench-ink x=12 y=0 w=576 h=1024 color=#f6f1e8 width=8\n\
                    rect x=0 y=0 w=600 h=104 color=#000000a0\n\
                    button x=16 y=20 w=240 h=64 text=Annuler tap=\"event c\" font=sans size=32 align=center bg=#00000040 border=#ffffffcc radius=26\n\
                    rect x=110 y=916 w=380 h=88 color=#000000a0 radius=44\n";
        let l = parse(draw, &[], &|_| None).unwrap();
        crate::layout::set_ram_image("bench-canvas", Some((576, 1024, (0..576 * 1024).map(|i| 0x8000 | (i % 0x7fff) as u16).collect()))).unwrap();
        crate::layout::ink("bench-ink", true, |i| i.strokes.clear());
        for k in 0..600 {
            crate::layout::ink_point("bench-ink", k % 100 == 0, ((k * 7) % 560, 120 + (k * 13) % 780), (0xffff, 8));
        }
        let mut fb = vec![0u16; W * H];
        let c = l.first();
        let t = std::time::Instant::now();
        for _ in 0..10 {
            render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &c });
        }
        println!("draw page, 600 ink points: {:?} per render", t.elapsed() / 10);
        crate::layout::set_ram_image("bench-canvas", None).unwrap();
        // OETD_LAYOUT=<file>: a real layout, page by page.
        if let Ok(src) = std::fs::read_to_string(std::env::var("OETD_LAYOUT").unwrap_or_default()) {
            let l = parse(&src, &crate::layout::ids(), &|_| None).unwrap();
            let mut fb = vec![0u16; W * H];
            for p in 0..l.pages.len() {
                let c = Ctx { page: Some(p), ..Ctx::default() };
                let t = std::time::Instant::now();
                for _ in 0..10 {
                    render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &c });
                }
                println!("page {:10} {:?}", l.pages[p], t.elapsed() / 10);
            }
        }
    }

    #[test]
    fn view_changes_only_with_what_the_page_uses() {
        let l = parse("oetd-ui 1\npage a\nrect x=0 y=0 w=20 h=20 color=#ffffff show=d0\nlabel x=0 y=40 w=200 h=20 text=\"{n}\"\npage b\nlabel x=0 y=0 w=200 h=20 text=\"{m}\"\n", &[], &|_| None).unwrap();
        let mut c = l.first();
        let v = view(&l, &c);
        c.vars.insert("zz".into(), "1".into());
        c.vars.insert("m".into(), "x".into()); // used on page b only
        assert_eq!(view(&l, &c), v);
        for (k, val) in [("d0", "1"), ("n", "2")] {
            c.vars.insert(k.into(), val.into());
            assert_ne!(view(&l, &c), v, "{k}");
        }
    }

    #[test]
    fn dirty_rows_repaint_what_a_full_render_draws() {
        let l = parse("oetd-ui 1\npage frame\nvideo x=0 y=0 w=600 h=1024\nrect x=0 y=400 w=600 h=300 color=#0a080ea0\n\
                       rect x=289 y=365 w=22 h=22 color=#0a080e radius=11 show=count\nrect x=289 y=365 w=22 h=22 color=#e8b54b radius=11 show=d0\n\
                       rect x=433 y=476 w=22 h=22 color=#e8b54b radius=11 show=d5\n\
                       label x=32 y=448 w=536 h=157 text=\"{count}\" font=sans size=128 color=#e8b54b align=center\n\
                       button x=24 y=888 w=184 h=120 text=Back tap=\"event b\" font=sans size=32 radius=16\n", &[], &|_| None).unwrap();
        let draw = |fb: &mut Vec<u16>, c: &Ctx, flash| render(fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash, ctx: c });
        let mut c = l.first();
        let (mut px, mut flash) = (vec![0u16; W * H], None);
        draw(&mut px, &c, flash);
        for (k, v, f) in [("count", "3", None), ("d0", "1", None), ("d5", "1", None), ("d0", "", None), ("count", "2", Some(5)), ("zz", "1", None), ("count", "", None)] {
            let old = view(&l, &c);
            c.vars.insert(k.into(), v.into());
            if let Some(r) = dirty(&l, &old, &view(&l, &c), [flash, f]) {
                let mut s = px.clone();
                render_rows(&mut s, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: f, ctx: &c }, r.clone());
                px[r.start * W..r.end * W].copy_from_slice(&s[r.start * W..r.end * W]);
            } else {
                assert_eq!(k, "zz", "only an unused variable repaints nothing");
            }
            flash = f;
            let mut full = vec![0u16; W * H];
            draw(&mut full, &c, f);
            assert!(px == full, "{k}={v}");
        }
    }

    #[test]
    fn translucent_over_the_video_and_over_the_background() {
        let src = "oetd-ui 1\nscreen bg=#ffffff\nvideo x=0 y=0 w=600 h=400\n\
                   rect x=0 y=300 w=600 h=200 color=#00000080 radius=8\n\
                   label x=0 y=320 w=600 h=60 text=\"Photo 2/4\" font=sans size=32 align=center color=#ffffff\n";
        let l = parse(src, &[], &|_| None).unwrap();
        let mut fb = vec![0x1234u16; W * H];
        render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &Ctx::default() });
        let (veil_on_video, veil_on_bg) = (fb[350 * W + 10], fb[450 * W + 10]);
        assert_eq!(crate::sans::rgba(veil_on_video), (0, 0, 0, 7), "over the band: a translucent overlay pixel for video.c");
        assert_eq!(crate::sans::rgba(veil_on_bg), (17, 17, 17, 15), "over the white background: blended (80 = 4/8), opaque");
        assert_eq!(fb[100 * W + 10], 0, "the rest of the band stays transparent");
        assert!(fb[320 * W..380 * W].contains(&VALUE), "opaque text over the veil");
        assert!(parse(&src.replace("#00000080", "#0000008"), &[], &|_| None).unwrap_err().1.contains("#rrggbbaa"));
    }

    #[test]
    fn translucent_rounded_button_leaves_its_corners_alone() {
        let src = "oetd-ui 1\nvideo none\npage a\nrect x=0 y=0 w=600 h=200 color=#203040\n\
                   button x=20 y=20 w=240 h=64 text=\"Annuler\" tap=\"event x\" font=sans size=32 bg=#00000040 border=#ffffffcc radius=26\n";
        let l = parse(src, &[], &|_| None).unwrap();
        let mut fb = vec![0u16; W * H];
        render(&mut fb, &l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &l.first() });
        let bg = rgb555(0x20, 0x30, 0x40);
        for (x, y) in [(20, 20), (21, 22), (259, 20), (20, 83), (259, 83)] {
            assert_eq!(fb[y * W + x], bg, "corner pixel {x},{y} outside the arc");
        }
        // Inside the corner squares the fill is the same as in the middle of the button (no border under it).
        assert_eq!(fb[24 * W + 40], fb[24 * W + 150], "corner square inside the arc = the fill");
    }

    #[test]
    fn ink_delta_matches_a_full_render() {
        let _screen = crate::layout::TEST_SCREEN.lock().unwrap(); // the ink store is global
        let src = "oetd-ui 1\nscreen bg=#102030\nvideo none\nink name=delta x=12 y=0 w=576 h=1024 color=#ffffff width=8\n\
                   rect x=0 y=0 w=600 h=104 color=#000000a0\n";
        let l = parse(src, &[], &|_| None).unwrap();
        let (c, live) = (l.first(), |fb: &mut Vec<u16>, l: &Layout| render(fb, l, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &l.first() }));
        crate::layout::ink("delta", true, |i| i.strokes.clear());
        crate::layout::ink_point("delta", true, (100, 300), (0xffff, 8));
        crate::layout::ink_point("delta", false, (150, 340), (0xffff, 8));
        let mut fb = vec![0u16; W * H];
        let seen = ink_seen(&l, &c);
        live(&mut fb, &l);
        crate::layout::ink_point("delta", false, (220, 400), (0xffff, 8));
        crate::layout::ink_point("delta", true, (300, 500), (0xffff, 8)); // a new stroke
        let seen = ink_delta(&mut fb, &l, &c, &seen).expect("clear of the bar: drawn incrementally");
        let mut full = vec![0u16; W * H];
        live(&mut full, &l);
        assert!(fb == full, "the delta draws what a full render draws");
        assert_eq!(seen["delta"], [3, 1]);
        crate::layout::ink_point("delta", false, (300, 60), (0xffff, 8)); // under the translucent bar
        assert!(ink_delta(&mut fb, &l, &c, &seen).is_none(), "under a later widget: full render");
        crate::layout::ink("delta", true, |i| i.strokes.pop());
        assert!(ink_delta(&mut fb, &l, &c, &seen).is_none(), "undo: full render");
        crate::layout::ink("delta", true, |i| i.strokes.clear());
    }

    #[test]
    fn decoration_over_a_button_does_not_block_it() {
        let src = "oetd-ui 1\nvideo none\nbutton x=0 y=0 w=200 h=100 text=Go tap=\"event go\"\n\
                   rect x=10 y=10 w=60 h=60 border=#ffffff radius=8\nlabel x=100 y=10 w=90 h=30 text=x\n\
                   button x=300 y=0 w=100 h=100 text=off tap=\"event off\" enabled=never\nrect x=300 y=0 w=50 h=50 color=#ffffff\n";
        let l = parse(src, &[], &|_| None).unwrap();
        assert_eq!(l.hit(20, 20), Some((0, "event go")), "through the rect");
        assert_eq!(l.hit(120, 20), Some((0, "event go")), "through the label");
        assert_eq!(l.hit(310, 10), None, "a disabled button still swallows, under a rect too");
    }

    #[test]
    fn minimum_sizes_render_at_the_corners() {
        for (w, h, spec) in [(16, 26, "tile id=temp"), (8, 4, "button text=go tap=\"set lights cycle\""), (1, 1, "label text=a"), (1, 1, "value id=temp field=celsius"), (1, 1, "rect color=#ff0000")] {
            for (x, y) in [(0, 0), (W - w, H - h)] {
                let src = format!("oetd-ui 1\nvideo none\n{spec} x={x} y={y} w={w} h={h}\n");
                let l = parse(&src, &["temp", "lights"], &|_| None).unwrap();
                let mut fb = vec![0u16; W * H];
                render(&mut fb, &l, &Live { tile: &|_| ("12345 abcdef\nx".into(), false), get: &|_| None, flash: None, ctx: &Ctx::default() });
            }
        }
    }

    #[test]
    fn layout_switch_with_active_flash_never_panics() {
        // Large layout (~120 widgets): 120 buttons laid out in a 10x12 grid, so idx = 100 is a valid button.
        let mut large_src = String::from("oetd-ui 1\nscreen bg=#10141c\nvideo none\npage main\n");
        for i in 0..120usize {
            let col = i % 10;
            let row = i / 10;
            large_src += &format!(
                "button x={} y={} w=56 h=76 text=\"B{i}\" tap=\"event b{i}\"\n",
                col * 60 + 2,
                row * 80 + 2
            );
        }
        let large = parse(&large_src, &[], &|_| None).unwrap();
        assert_eq!(large.widgets.len(), 120);

        // Small layout (~15 widgets): 15 buttons.
        let mut small_src = String::from("oetd-ui 1\nscreen bg=#080a0e\nvideo none\npage main\n");
        for i in 0..15usize {
            small_src += &format!(
                "button x=20 y={} w=560 h=56 text=\"S{i}\" tap=\"event s{i}\"\n",
                i * 64 + 8
            );
        }
        let small = parse(&small_src, &[], &|_| None).unwrap();
        assert_eq!(small.widgets.len(), 15);

        // Simulate tapping widget idx = 100 on the large layout (col=0, row=10 -> x=2..58, y=802..878).
        let large_ctx = large.first();
        assert_eq!(large.hit_in(20, 820, &large_ctx), Some((100, "event b100")));

        // Switch to the small layout while flash = [Some(100), None] is still active.
        let small_ctx = small.first();
        let old_large_view = view(&large, &large_ctx);
        let small_view = view(&small, &small_ctx);
        let mut fb = vec![0u16; W * H];

        // 1) Pure flash expiry on the small layout with out-of-bounds flash index must not panic.
        assert_eq!(dirty(&small, &small_view, &small_view, [Some(100), None]), None);
        assert_eq!(dirty(&small, &small_view, &small_view, [None, Some(100)]), None);

        // 2) View diff + out-of-bounds flash during layout switch must compute valid rows and render cleanly.
        let rows = dirty(&small, &old_large_view, &small_view, [Some(100), None]).unwrap();
        assert!(rows.start < rows.end && rows.end <= H, "rows out of bounds: {rows:?}");
        render_rows(
            &mut fb,
            &small,
            &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: Some(100), ctx: &small_ctx },
            rows,
        );
        // Full render_rows with stale flash = Some(100) must match a clean render with flash = None.
        let mut clean = vec![0u16; W * H];
        render(&mut fb, &small, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: Some(100), ctx: &small_ctx });
        render(&mut clean, &small, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &small_ctx });
        assert!(fb == clean, "out-of-bounds flash must not alter any widget in the small layout");
    }

    #[test]
    fn touch_coordinate_simulation_across_pages_and_states() {
        let _screen = crate::layout::TEST_SCREEN.lock().unwrap();
        let src = "\
oetd-ui 1
screen bg=#0c1018
video none
page home
button x=20 y=40 w=240 h=80 text=\"Hidden\" tap=\"event hidden_hit\" show=sim_show
button x=300 y=40 w=240 h=80 text=\"Gated\" tap=\"event gated_hit\" enabled=sim_en
button x=20 y=160 w=240 h=80 text=\"Toggle\" tap=\"event toggle_hit\" bg=#202430 border=#404860 checked_bg=#e8b54b checked=sim_chk
button x=300 y=160 w=240 h=80 text=\"Covered\" tap=\"event covered_hit\"
rect x=310 y=170 w=100 h=60 border=#ffffff radius=8
label x=420 y=180 w=100 h=40 text=\"Badge\"
button x=20 y=300 w=520 h=80 text=\"Go Draw\" tap=\"page draw\"
page draw
ink name=sim_ink x=12 y=120 w=576 h=780 color=#ffffff width=8
rect x=0 y=0 w=600 h=100 color=#000000a0
button x=20 y=16 w=200 h=68 text=\"Back\" tap=\"page home\"
label x=240 y=30 w=340 h=40 text=\"{sim_status}\"
";
        let l = parse(src, &[], &|_| None).unwrap();
        crate::layout::install(l);
        crate::layout::ink("sim_ink", true, |i| i.strokes.clear());
        for k in ["sim_show", "sim_en", "sim_chk", "sim_status"] {
            crate::layout::set_var(k, "").unwrap();
        }
        let st = std::sync::Arc::new(crate::state::State::default());
        let rx = st.subscribe();

        let tap_at = |x: i32, y: i32| {
            let p = crate::backend::on_press(x, y, &st);
            crate::backend::on_release(x, y, p, &st);
        };

        // 1) Visible vs hidden (`show=sim_show`): hidden button must NOT hit or fire.
        tap_at(100, 80);
        assert!(rx.try_recv().is_err(), "hidden button must not fire");
        crate::layout::set_var("sim_show", "1").unwrap();
        tap_at(100, 80);
        let (id, v) = rx.try_recv().unwrap();
        assert_eq!(id, "event");
        assert!(v.contains("\"name\":\"hidden_hit\""), "{v}");

        // 2) Enabled vs disabled (`enabled=sim_en`): disabled button must NOT fire.
        tap_at(400, 80);
        assert!(rx.try_recv().is_err(), "disabled button must not fire");
        crate::layout::set_var("sim_en", "1").unwrap();
        tap_at(400, 80);
        let (id, v) = rx.try_recv().unwrap();
        assert_eq!(id, "event");
        assert!(v.contains("\"name\":\"gated_hit\""), "{v}");

        // 3) Checked toggle states (`checked=sim_chk`): renders unchecked vs checked_bg and stays tappable.
        let (_, cur) = crate::layout::current();
        let draw_now = || {
            let mut fb = vec![0u16; W * H];
            let ctx = crate::layout::ctx(&cur);
            render(&mut fb, &cur, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &ctx });
            fb
        };
        let unchecked_px = draw_now()[170 * W + 30];
        assert_eq!(unchecked_px, rgb555(0x20, 0x24, 0x30));
        tap_at(100, 200);
        assert!(rx.try_recv().unwrap().1.contains("\"name\":\"toggle_hit\""));

        crate::layout::set_var("sim_chk", "1").unwrap();
        let checked_px = draw_now()[170 * W + 30];
        assert_eq!(checked_px, rgb555(0xe8, 0xb5, 0x4b), "checked button uses checked_bg");
        tap_at(100, 200);
        assert!(rx.try_recv().unwrap().1.contains("\"name\":\"toggle_hit\""));

        // 4) Decorative rect & label overlays on top of button must NOT block taps.
        tap_at(350, 200); // directly over the decorative rect
        assert!(rx.try_recv().unwrap().1.contains("\"name\":\"covered_hit\""));
        tap_at(460, 200); // directly over the decorative label
        assert!(rx.try_recv().unwrap().1.contains("\"name\":\"covered_hit\""));

        // 5) Tap page navigation button to switch to `draw` page, draw multiple ink strokes,
        //    and verify ink_delta + dirty-row delta repaint matches a full render.
        tap_at(200, 340);
        assert_eq!(crate::layout::page(), "draw");
        assert_eq!(rx.try_recv().unwrap(), ("page".into(), "{\"name\":\"draw\"}".into()));

        let (_, cur) = crate::layout::current();
        let c_draw = crate::layout::ctx(&cur);
        let mut fb = vec![0u16; W * H];
        let mut seen = ink_seen(&cur, &c_draw);
        render(&mut fb, &cur, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &c_draw });

        // First stroke on ink canvas (x=12..588, y=120..900)
        let s1 = crate::backend::ink_begin(100, 300, &st).expect("ink_begin on canvas");
        crate::backend::ink_move(&s1, 180, 360);
        crate::backend::ink_move(&s1, 260, 420);
        crate::backend::ink_end(s1, &st);
        let (id, v) = rx.try_recv().unwrap();
        assert_eq!(id, "ink");
        assert!(v.contains("\"name\":\"sim_ink\",\"strokes\":1"), "{v}");
        seen = ink_delta(&mut fb, &cur, &c_draw, &seen).expect("stroke 1 delta");

        // Second stroke with a different color/width
        crate::layout::ink("sim_ink", true, |i| {
            i.color = Some(rgb555(255, 80, 80));
            i.width = Some(6);
        });
        let s2 = crate::backend::ink_begin(300, 500, &st).expect("second stroke");
        crate::backend::ink_move(&s2, 360, 560);
        crate::backend::ink_end(s2, &st);
        let (id, v) = rx.try_recv().unwrap();
        assert_eq!(id, "ink");
        assert!(v.contains("\"name\":\"sim_ink\",\"strokes\":2"), "{v}");
        let seen2 = ink_delta(&mut fb, &cur, &c_draw, &seen).expect("stroke 2 delta");
        assert_eq!(seen2["sim_ink"], [3, 2]);

        // Also update the label variable on `draw` page and apply dirty-row repaint.
        let old_v = view(&cur, &c_draw);
        crate::layout::set_var("sim_status", "2 strokes").unwrap();
        let c_draw2 = crate::layout::ctx(&cur);
        let new_v = view(&cur, &c_draw2);
        let rows = dirty(&cur, &old_v, &new_v, [None, None]).expect("label update marks rows dirty");
        let mut scratch = fb.clone();
        render_rows(&mut scratch, &cur, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &c_draw2 }, rows.clone());
        fb[rows.start * W..rows.end * W].copy_from_slice(&scratch[rows.start * W..rows.end * W]);

        // Compare incremental (ink_delta + dirty render_rows) framebuffer with full render.
        let mut full = vec![0u16; W * H];
        render(&mut full, &cur, &Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &c_draw2 });
        assert!(fb == full, "multi-stroke ink_delta + dirty-row repaint must match full render");

        // Tap Back button on draw page -> returns to home page.
        tap_at(100, 50);
        assert_eq!(crate::layout::page(), "home");
        assert_eq!(rx.try_recv().unwrap(), ("page".into(), "{\"name\":\"home\"}".into()));

        // Clean up global state.
        crate::layout::ink("sim_ink", true, |i| i.strokes.clear());
        for k in ["sim_show", "sim_en", "sim_chk", "sim_status"] {
            crate::layout::set_var(k, "").unwrap();
        }
        crate::layout::install(builtin());
    }
}
