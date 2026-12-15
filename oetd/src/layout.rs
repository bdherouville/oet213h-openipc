// Screen layouts, format `oetd-ui 1` (docs/spec/oetd-ui.md §2): one widget per line, `key=value`
// tokens, double-quoted strings. A file is accepted whole or rejected with the first bad line.
use crate::ui::{rgb555, H, W};
use std::{
    collections::BTreeMap,
    fs, io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The camera band when `video` gives no size.
pub const VIDEO_W: usize = 338;
pub const VIDEO_H: usize = 600;
/// The smallest band video.c scales to; sizes are even (TDE works on 4:2:0 pairs).
const VIDEO_MIN: usize = 64;
const MAX_WIDGETS: usize = 512;
const MAX_FILE: usize = 64 << 10;
const MAX_IMAGES: usize = 2 << 20;
pub const BUILTIN: &str = include_str!("../default.ui");

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// `mono`: the 8x8 font, `size` 1-8 times 8 px. `sans`: Montserrat, `size` in px (sans.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Font {
    Mono,
    Sans,
}

#[derive(Debug, PartialEq)]
pub struct Text {
    pub text: String,
    pub size: usize,
    pub font: Font,
    pub color: u16,
    pub align: Align,
}

#[derive(Debug, PartialEq)]
pub enum Kind {
    Tile { id: String, title: String },
    Value { id: String, field: String, text: Text },
    Label(Text),
    /// `radius` None = the v1 chamfered box; `on` = (bg, border, text colour) when checked or just tapped,
    /// None = the platform's green.
    Button { text: Text, bg: u16, border: u16, radius: Option<usize>, border_w: usize, on: (Option<u16>, Option<u16>, Option<u16>) },
    /// A finger-drawing area (#10): the strokes are in the run-time store of `name` (`ink`), drawn with the
    /// pen of that store, else `color` and `width`.
    Ink { name: String, color: u16, width: usize },
    /// `fill` None = an outline; corners anti-aliased when `radius` > 0.
    Rect { fill: Option<u16>, border: Option<u16>, border_w: usize, radius: usize },
    /// `px` from images/ when the layout was read; a run-time image of the same name (`ui image-ram`)
    /// is drawn instead. Drawn from the top-left corner, cut at the widget's w x h.
    Image { name: String, w: usize, px: Option<Vec<u16>> },
}

/// x, y, w, h.
pub type Rect = (usize, usize, usize, usize);

/// `show=`, `enabled=` or `checked=`: true when the variable is set, not empty, not `0`/`false`
/// (`!var` inverts it).
#[derive(Debug, PartialEq)]
pub struct Cond {
    pub var: String,
    pub neg: bool,
}

#[derive(Debug, PartialEq)]
pub struct Widget {
    /// Index in `Layout::pages`; None = drawn on every page.
    pub page: Option<usize>,
    pub show: Option<Cond>,
    pub enabled: Option<Cond>,
    pub checked: Option<Cond>,
    pub kind: Kind,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub tap: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Layout {
    pub bg: u16,
    /// The camera band of pages without a `video` line of their own; None = `video none`.
    pub video: Option<Rect>,
    /// `page <name>` lines in file order; empty = one implicit page.
    pub pages: Vec<String>,
    /// Per page: Some(band) when the page has its own `video` line.
    pub page_video: Vec<Option<Option<Rect>>>,
    pub widgets: Vec<Widget>,
}

/// A rejected file: 1-based line number (0 = the whole file) and the reason.
#[derive(Debug, PartialEq)]
pub struct Error(pub usize, pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "line {}: {}", self.0, self.1)
    }
}

/// `name` loads `images/<name>.img`: (w, h, pixels).
pub type Images<'a> = &'a dyn Fn(&str) -> Option<(usize, usize, Vec<u16>)>;

/// Splits `widget k=v k="v v"` into the name and its keys.
fn tokens(line: &str) -> Result<(String, BTreeMap<String, String>), String> {
    let mut c = line.chars().peekable();
    let mut words = vec![];
    loop {
        while c.next_if(|ch| ch.is_whitespace()).is_some() {}
        let Some(&first) = c.peek() else { break };
        if first == '#' {
            break;
        }
        let mut w = String::new();
        while let Some(ch) = c.next_if(|ch| !ch.is_whitespace()) {
            if ch != '"' {
                w.push(ch);
                continue;
            }
            loop {
                match c.next() {
                    None => return Err("unterminated string".into()),
                    Some('"') => break,
                    Some('\\') => match c.next() {
                        Some('n') => w.push('\n'),
                        Some(e @ ('"' | '\\')) => w.push(e),
                        _ => return Err("bad escape (only \\\" \\\\ \\n)".into()),
                    },
                    Some(ch) => w.push(ch),
                }
            }
        }
        words.push(w);
    }
    let mut it = words.into_iter();
    let name = it.next().unwrap_or_default();
    let mut keys = BTreeMap::new();
    for t in it {
        if name == "video" && t == "none" {
            keys.insert("none".into(), String::new());
            continue;
        }
        if name == "page" && keys.is_empty() && !t.contains('=') {
            keys.insert("name".into(), t);
            continue;
        }
        let (k, v) = t.split_once('=').ok_or(format!("expected key=value, got {t}"))?;
        if keys.insert(k.to_string(), v.to_string()).is_some() {
            return Err(format!("duplicate key {k}"));
        }
    }
    Ok((name, keys))
}

struct Keys(BTreeMap<String, String>);

impl Keys {
    fn take(&mut self, k: &str) -> Result<String, String> {
        self.0.remove(k).ok_or(format!("missing {k}"))
    }
    fn num(&mut self, k: &str) -> Result<usize, String> {
        let v = self.take(k)?;
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("{k}={v}: not a number"));
        }
        v.parse().ok().filter(|n| *n <= H).ok_or(format!("{k}={v}: over {H}"))
    }
    fn color(&mut self, k: &str, default: Option<&str>) -> Result<u16, String> {
        let v = self.0.remove(k).or(default.map(String::from)).ok_or(format!("missing {k}"))?;
        parse_color(&v).map_err(|e| format!("{k}={e}"))
    }
    fn opt_color(&mut self, k: &str) -> Result<Option<u16>, String> {
        if self.0.contains_key(k) { self.color(k, None).map(Some) } else { Ok(None) }
    }
    fn opt_num(&mut self, k: &str) -> Result<Option<usize>, String> {
        if self.0.contains_key(k) { self.num(k).map(Some) } else { Ok(None) }
    }
    fn text(&mut self, text: String) -> Result<Text, String> {
        let font = match self.0.remove("font").as_deref() {
            None | Some("mono") => Font::Mono,
            Some("sans") => Font::Sans,
            Some(f) => return Err(format!("font={f}: expected mono or sans")),
        };
        let size = match (font, self.0.remove("size").as_deref()) {
            (Font::Mono, None) => 2,
            (Font::Mono, Some(s @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"))) => s.parse().unwrap(),
            (Font::Mono, Some(s)) => return Err(format!("size={s}: expected 1-8")),
            (Font::Sans, None) => 24,
            (Font::Sans, Some(s)) => s.parse().ok().filter(|n| crate::sans::sizes().contains(n)).ok_or(format!("size={s}: font=sans has {:?} px", crate::sans::sizes()))?,
        };
        let align = match self.0.remove("align").as_deref() {
            None | Some("left") => Align::Left,
            Some("center") => Align::Center,
            Some("right") => Align::Right,
            Some(a) => return Err(format!("align={a}: expected left, center or right")),
        };
        Ok(Text { text, size, font, color: self.color("color", Some("#ffffff"))?, align })
    }
    fn done(self) -> Result<(), String> {
        match self.0.keys().next() {
            Some(k) => Err(format!("unknown key {k}")),
            None => Ok(()),
        }
    }
}

/// A radius and a border both fit in half the smaller side.
fn corners(radius: usize, border_w: usize, w: usize, h: usize) -> Result<(), String> {
    match () {
        _ if 2 * radius > w.min(h) => Err(format!("radius={radius}: over half of {w}x{h}")),
        _ if 2 * border_w > w.min(h) => Err(format!("border_w={border_w}: over half of {w}x{h}")),
        _ => Ok(()),
    }
}

/// `#rrggbb` as RGB555 with bit 15 set, or `#rrggbbaa` with an alpha (sans::rgba; `ff` = opaque, `00` = none).
pub fn parse_color(v: &str) -> Result<u16, String> {
    let hex = v.strip_prefix('#').filter(|h| (h.len() == 6 || h.len() == 8) && h.bytes().all(|b| b.is_ascii_hexdigit()));
    let h = hex.ok_or(format!("{v}: expected #rrggbb or #rrggbbaa"))?;
    let n = u32::from_str_radix(&h[..6], 16).unwrap();
    let c = rgb555((n >> 16) as u16 & 0xff, (n >> 8) as u16 & 0xff, n as u16 & 0xff);
    let a = h.get(6..).filter(|a| !a.is_empty()).map_or(255, |a| u16::from_str_radix(a, 16).unwrap());
    let (r, g, b, _) = crate::sans::rgba(c);
    Ok(crate::sans::pack(r, g, b, (a * 15 + 127) / 255))
}

fn id_ok(id: &str, ids: &[&str]) -> Result<String, String> {
    ids.contains(&id).then(|| id.to_string()).ok_or(format!("unknown id {id}"))
}

/// `set <id> <value>`, `event <name>` (to the apps) or `page <name>` (checked once the file is read).
fn tap_ok(t: &str, ids: &[&str]) -> Result<String, String> {
    let mut w = t.splitn(3, ' ');
    match (w.next(), w.next(), w.next()) {
        (Some("set"), Some(id), Some(v)) if !v.trim().is_empty() => id_ok(id, ids).map(|_| t.to_string()),
        (Some("event"), Some(n), None) if event_ok(n) => Ok(t.to_string()),
        (Some("page"), Some(n), None) if name_ok(n) => Ok(t.to_string()),
        _ => Err(format!("tap \"{t}\": expected \"set <id> <value>\", \"event <name>\" or \"page <name>\"")),
    }
}

/// An event name: `[a-z0-9_.:-]{1,64}`.
pub fn event_ok(n: &str) -> bool {
    (1..=64).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.:-".contains(&b))
}

/// A variable name: `[a-z0-9_]{1,32}`.
pub fn var_ok(n: &str) -> bool {
    (1..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn cond(k: &mut Keys, key: &str) -> Result<Option<Cond>, String> {
    let Some(v) = k.0.remove(key) else { return Ok(None) };
    let (neg, var) = v.strip_prefix('!').map_or((false, v.as_str()), |r| (true, r));
    if !var_ok(var) {
        return Err(format!("{key}={v}: expected a variable name, [!][a-z0-9_]{{1,32}}"));
    }
    Ok(Some(Cond { var: var.into(), neg }))
}

pub fn name_ok(n: &str) -> bool {
    (1..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Parses and checks a whole file. `ids` are the enabled oetd ids.
pub fn parse(src: &str, ids: &[&str], images: Images) -> Result<Layout, Error> {
    if src.len() > MAX_FILE {
        return Err(Error(0, format!("file is over {} KiB", MAX_FILE >> 10)));
    }
    let mut l = Layout { bg: rgb555(8, 10, 14), video: Some((131, 0, VIDEO_W, VIDEO_H)), pages: vec![], page_video: vec![], widgets: vec![] };
    let mut page_taps = vec![]; // (line, page name) of every `tap="page …"`, checked at the end
    let (mut header, mut seen_screen, mut seen_video, mut image_bytes) = (false, false, false, 0);
    for (n, raw) in src.lines().enumerate().map(|(n, s)| (n + 1, s)) {
        let e = |m: String| Error(n, m);
        if !header {
            match raw.split('#').next().unwrap().trim() {
                "" => continue,
                "oetd-ui 1" => header = true,
                _ => return Err(e("the first line must be \"oetd-ui 1\"".into())),
            }
            continue;
        }
        let (name, keys) = tokens(raw).map_err(e)?;
        if name.is_empty() {
            continue;
        }
        let mut k = Keys(keys);
        match name.as_str() {
            "screen" => {
                if seen_screen || !l.widgets.is_empty() || seen_video || !l.pages.is_empty() {
                    return Err(e("screen must come once, before any other widget".into()));
                }
                seen_screen = true;
                l.bg = k.color("bg", Some("#080a0e")).map_err(e)?;
                k.done().map_err(e)?;
                continue;
            }
            "video" => {
                // Before the first page: every page's band. After a `page` line: that page's only.
                let twice = match l.page_video.last() {
                    Some(v) => v.is_some(),
                    None => seen_video,
                };
                if twice {
                    return Err(e("video given twice".into()));
                }
                let v = if k.0.remove("none").is_some() {
                    None
                } else {
                    let (x, y) = (k.num("x").map_err(e)?, k.num("y").map_err(e)?);
                    let (w, h) = match (k.0.contains_key("w"), k.0.contains_key("h")) {
                        (false, false) => (VIDEO_W, VIDEO_H),
                        _ => (k.num("w").map_err(e)?, k.num("h").map_err(e)?),
                    };
                    if w < VIDEO_MIN || h < VIDEO_MIN || w % 2 == 1 || h % 2 == 1 {
                        return Err(e(format!("video size {w}x{h}: expected even sizes of at least {VIDEO_MIN}")));
                    }
                    if x + w > W || y + h > H {
                        return Err(e(format!("video at {x},{y} size {w}x{h} does not fit on the screen")));
                    }
                    Some((x, y, w, h))
                };
                k.done().map_err(e)?;
                match l.page_video.last_mut() {
                    Some(p) => *p = Some(v),
                    None => (seen_video, l.video) = (true, v),
                }
                continue;
            }
            "page" => {
                let p = k.take("name").map_err(e)?;
                if !name_ok(&p) {
                    return Err(e(format!("page {p}: expected [a-z0-9_-]{{1,32}}")));
                }
                if l.pages.contains(&p) {
                    return Err(e(format!("page {p} given twice")));
                }
                k.done().map_err(e)?;
                l.pages.push(p);
                l.page_video.push(None);
                continue;
            }
            _ => {}
        }
        if !["tile", "value", "label", "button", "rect", "image", "ink"].contains(&name.as_str()) {
            return Err(e(format!("unknown widget {name}")));
        }
        if l.widgets.len() == MAX_WIDGETS {
            return Err(e(format!("more than {MAX_WIDGETS} widgets")));
        }
        let w = (|| -> Result<Widget, String> {
            let (x, y) = (k.num("x")?, k.num("y")?);
            let mut tap = None;
            let (kind, w, h) = match name.as_str() {
                "image" => {
                    let n = k.take("name")?;
                    if !name_ok(&n) {
                        return Err(format!("name={n}: expected [a-z0-9_-]{{1,32}}"));
                    }
                    // w= and h= make it a slot for a run-time image (`ui image-ram`); without them the
                    // image must exist, and gives the size.
                    let size = match (k.0.contains_key("w"), k.0.contains_key("h")) {
                        (false, false) => None,
                        _ => Some((k.num("w")?, k.num("h")?)),
                    };
                    let img = images(&n);
                    let (iw, ih, px) = match (img, size) {
                        (Some((iw, ih, px)), _) => (iw, ih, Some(px)),
                        (None, Some((w, h))) => (w, h, None),
                        (None, None) => return Err(format!("image {n} is missing or malformed (w= and h= make a slot for an app's run-time image)")),
                    };
                    image_bytes += px.as_ref().map_or(0, |p| p.len() * 2);
                    if image_bytes > MAX_IMAGES {
                        return Err(format!("images are over {} MiB", MAX_IMAGES >> 20));
                    }
                    let (w, h) = size.unwrap_or((iw, ih));
                    (Kind::Image { name: n, w: iw, px }, w, h)
                }
                _ => {
                    let (w, h) = (k.num("w")?, k.num("h")?);
                    let kind = match name.as_str() {
                        "tile" => {
                            let id = id_ok(&k.take("id")?, ids)?;
                            tap = k.0.remove("tap").map(|t| tap_ok(&t, ids)).transpose()?;
                            Kind::Tile { title: k.0.remove("title").unwrap_or_else(|| id.clone()), id }
                        }
                        "value" => {
                            let id = id_ok(&k.take("id")?, ids)?;
                            let field = k.take("field")?;
                            if field.is_empty() || !field.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                                return Err(format!("field={field}: expected [a-z_]+"));
                            }
                            Kind::Value { id, field, text: k.text(String::new())? }
                        }
                        "label" => {
                            let t = k.take("text")?;
                            Kind::Label(k.text(t)?)
                        }
                        "button" => {
                            let t = k.take("text")?;
                            tap = Some(tap_ok(&k.take("tap")?, ids)?);
                            let (bg, border) = (k.color("bg", Some("#1a1e28"))?, k.color("border", Some("#343a48"))?);
                            let (radius, border_w) = (k.opt_num("radius")?, k.opt_num("border_w")?.unwrap_or(1));
                            corners(radius.unwrap_or(0), border_w, w, h)?;
                            let on = (k.opt_color("checked_bg")?, k.opt_color("checked_border")?, k.opt_color("checked_color")?);
                            Kind::Button { text: k.text(t)?, bg, border, radius, border_w, on }
                        }
                        "ink" => {
                            let n = k.take("name")?;
                            if !name_ok(&n) {
                                return Err(format!("name={n}: expected [a-z0-9_-]{{1,32}}"));
                            }
                            let width = k.opt_num("width")?.unwrap_or(6);
                            if !(1..=64).contains(&width) {
                                return Err(format!("width={width}: expected 1-64"));
                            }
                            Kind::Ink { name: n, color: k.color("color", Some("#ffffff"))?, width }
                        }
                        "rect" => {
                            let (fill, border) = (k.opt_color("color")?, k.opt_color("border")?);
                            if fill.is_none() && border.is_none() {
                                return Err("missing color (or border= for an outline)".into());
                            }
                            let border_w = k.opt_num("border_w")?.unwrap_or(border.is_some() as usize);
                            let radius = k.opt_num("radius")?.unwrap_or(0);
                            corners(radius, border_w, w, h)?;
                            Kind::Rect { fill, border, border_w, radius }
                        }
                        other => return Err(format!("unknown widget {other}")),
                    };
                    (kind, w, h)
                }
            };
            if w == 0 || h == 0 || x + w > W || y + h > H {
                return Err(format!("{name} at {x},{y} size {w}x{h} does not fit on the 600x1024 screen"));
            }
            let (min_w, min_h) = match name.as_str() {
                "tile" => (16, 26), // 2 * GAP + 12, 2 * GAP + 22 (ui.rs)
                "button" => (8, 4),
                _ => (1, 1),
            };
            if w < min_w || h < min_h {
                return Err(format!("{name} size {w}x{h} is under the minimum {min_w}x{min_h}"));
            }
            let show = cond(&mut k, "show")?;
            let (enabled, checked) = (cond(&mut k, "enabled")?, cond(&mut k, "checked")?);
            if (enabled.is_some() || checked.is_some()) && tap.is_none() {
                return Err("enabled= and checked= need a tap".into());
            }
            let page = l.pages.len().checked_sub(1);
            Ok(Widget { page, show, enabled, checked, kind, x, y, w, h, tap })
        })()
        .map_err(e)?;
        k.done().map_err(e)?;
        if let Some(p) = w.tap.as_deref().and_then(|t| t.strip_prefix("page ")) {
            page_taps.push((n, p.to_string()));
        }
        l.widgets.push(w);
    }
    if !header {
        return Err(Error(0, "empty file (the first line must be \"oetd-ui 1\")".into()));
    }
    if let Some((n, p)) = page_taps.into_iter().find(|(_, p)| !l.pages.contains(p)) {
        return Err(Error(n, format!("tap to page {p}, which the file does not define")));
    }
    Ok(l)
}

/// What a draw or a touch depends on besides the layout: the page and the apps' variables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ctx {
    /// Index in `Layout::pages`; None when the layout has no pages.
    pub page: Option<usize>,
    pub vars: BTreeMap<String, String>,
}

impl Ctx {
    pub fn truth(&self, c: &Option<Cond>, default: bool) -> bool {
        c.as_ref().map_or(default, |c| {
            let v = self.vars.get(&c.var).map(String::as_str).unwrap_or("");
            (!v.is_empty() && v != "0" && v != "false") != c.neg
        })
    }

    /// `{name}` replaced by the variable (empty when unset); other braces are kept.
    pub fn subst(&self, s: &str) -> String {
        let mut o = String::new();
        let mut rest = s;
        while let Some(a) = rest.find('{') {
            o += &rest[..a];
            match rest[a + 1..].find('}').map(|b| &rest[a + 1..a + 1 + b]).filter(|n| var_ok(n)) {
                Some(n) => {
                    o += self.vars.get(n).map(String::as_str).unwrap_or("");
                    rest = &rest[a + n.len() + 2..];
                }
                None => {
                    o.push('{');
                    rest = &rest[a + 1..];
                }
            }
        }
        o + rest
    }
}

impl Layout {
    /// Drawn and touchable on the page of `c`.
    pub fn visible(&self, i: usize, c: &Ctx) -> bool {
        let w = &self.widgets[i];
        (w.page.is_none() || w.page == c.page) && c.truth(&w.show, true)
    }

    /// The camera band on the page of `c`.
    pub fn video_at(&self, c: &Ctx) -> Option<Rect> {
        c.page.and_then(|p| self.page_video[p]).unwrap_or(self.video)
    }

    /// The first page, the one shown when the layout is installed.
    pub fn first(&self) -> Ctx {
        Ctx { page: (!self.pages.is_empty()).then_some(0), vars: BTreeMap::new() }
    }

    /// `hit_in` on the first page with no variables.
    #[cfg(test)]
    pub fn hit(&self, x: i32, y: i32) -> Option<(usize, &str)> {
        self.hit_in(x, y, &self.first())
    }

    /// The topmost visible tappable widget under (x, y): its index and its tap. Only tiles, buttons and inks
    /// take a touch; rects, labels, values and images are transparent to it (drawn over a button, they do
    /// not block it). A disabled button, or a tile without a tap, swallows the touch.
    pub fn hit_in(&self, x: i32, y: i32, c: &Ctx) -> Option<(usize, &str)> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        let touchable = |w: &Widget| matches!(w.kind, Kind::Tile { .. } | Kind::Button { .. } | Kind::Ink { .. });
        self.widgets.iter().enumerate().rev().filter(|(i, w)| self.visible(*i, c) && touchable(w)).find_map(|(i, w)| {
            let inside = x >= w.x && x < w.x + w.w && y >= w.y && y < w.y + w.h;
            match (&w.kind, &w.tap) {
                (Kind::Tile { .. } | Kind::Button { .. }, Some(t)) if inside && c.truth(&w.enabled, true) => Some((i, t.as_str())),
                _ if inside => Some((i, "")),
                _ => None,
            }
        })
        .filter(|(_, t)| !t.is_empty())
    }
}

/// `images/<name>.img`: u32 LE width, u32 LE height, then w*h ARGB1555 pixels, u16 LE.
pub fn decode_image(b: &[u8]) -> Option<(usize, usize, Vec<u16>)> {
    let w = u32::from_le_bytes(b.get(0..4)?.try_into().ok()?) as usize;
    let h = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
    if w == 0 || h == 0 || w > W || h > H || b.len() != 8 + w * h * 2 {
        return None;
    }
    Some((w, h, b[8..].chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect()))
}

/// Tests that install a layout hold this: the layout on screen is one global.
#[cfg(test)]
pub static TEST_SCREEN: Mutex<()> = Mutex::new(());

/// The layout on screen, and a counter bumped by every change so the draw loop notices.
static CURRENT: Mutex<Option<(u64, Arc<Layout>)>> = Mutex::new(None);

pub fn current() -> (u64, Arc<Layout>) {
    let mut g = CURRENT.lock().unwrap();
    g.get_or_insert_with(|| (0, Arc::new(builtin()))).clone()
}

pub fn install(l: Layout) {
    let mut g = CURRENT.lock().unwrap();
    let gen = g.as_ref().map_or(0, |c| c.0) + 1;
    RUNTIME.lock().unwrap().0 = l.pages.first().cloned().unwrap_or_default();
    *g = Some((gen, Arc::new(l)));
    crate::backend::display::wake();
}

/// The page shown (by name, so it survives nothing but a layout change) and the apps' variables.
static RUNTIME: Mutex<(String, BTreeMap<String, String>)> = Mutex::new((String::new(), BTreeMap::new()));
const MAX_VARS: usize = 256;
const MAX_VAR_LEN: usize = 1024;

/// The page and variables for drawing `l`.
pub fn ctx(l: &Layout) -> Ctx {
    let r = RUNTIME.lock().unwrap();
    let page = l.pages.iter().position(|p| *p == r.0).or((!l.pages.is_empty()).then_some(0));
    Ctx { page, vars: r.1.clone() }
}

pub fn page() -> String {
    RUNTIME.lock().unwrap().0.clone()
}

pub fn set_page(name: &str) -> Result<(), String> {
    if !current().1.pages.iter().any(|p| p == name) {
        return Err(format!("no page {name} in the current layout"));
    }
    RUNTIME.lock().unwrap().0 = name.into();
    crate::backend::display::wake();
    Ok(())
}

pub fn set_var(name: &str, text: &str) -> Result<(), String> {
    if !var_ok(name) {
        return Err(format!("variable {name}: expected [a-z0-9_]{{1,32}}"));
    }
    if text.len() > MAX_VAR_LEN {
        return Err(format!("variable {name}: over {MAX_VAR_LEN} bytes"));
    }
    let mut r = RUNTIME.lock().unwrap();
    if !r.1.contains_key(name) && r.1.len() == MAX_VARS {
        return Err(format!("more than {MAX_VARS} variables"));
    }
    r.1.insert(name.into(), text.into());
    drop(r);
    crate::backend::display::wake();
    Ok(())
}

pub fn vars() -> BTreeMap<String, String> {
    RUNTIME.lock().unwrap().1.clone()
}

pub fn ids() -> Vec<&'static str> {
    crate::spec::SPEC.iter().map(|s| s.0).collect()
}

pub fn builtin() -> Layout {
    parse(BUILTIN, &ids(), &|_| None).expect("default.ui")
}

fn image_in(dir: &str, name: &str) -> Option<(usize, usize, Vec<u16>)> {
    decode_image(&fs::read(format!("{dir}/images/{name}.img")).ok()?)
}

/// Finger drawing (#10), by `ink` name: the strokes in widget coordinates, and the pen set by the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ink {
    /// The app's pen (`ui ink-color|ink-width`); None = the widget's.
    pub color: Option<u16>,
    pub width: Option<usize>,
    #[allow(clippy::type_complexity)]
    pub strokes: Vec<(u16, usize, Vec<(i32, i32)>)>,
}
static INK: Mutex<(u64, BTreeMap<String, Ink>)> = Mutex::new((0, BTreeMap::new()));
const MAX_INK_POINTS: usize = 20000;

/// Reads (and with `change`, edits) the ink of `name`; a change redraws the screen.
pub fn ink<T>(name: &str, change: bool, f: impl FnOnce(&mut Ink) -> T) -> T {
    let mut g = INK.lock().unwrap();
    let r = f(g.1.entry(name.into()).or_default());
    g.0 += change as u64;
    drop(g);
    if change {
        crate::backend::display::wake();
    }
    r
}

/// Adds a point to the last stroke of `name`, or starts one; false when the ink is full.
pub fn ink_point(name: &str, start: bool, p: (i32, i32), pen: (u16, usize)) -> bool {
    ink(name, true, |i| {
        if i.strokes.iter().map(|s| s.2.len()).sum::<usize>() >= MAX_INK_POINTS {
            return false;
        }
        let (c, w) = (i.color.unwrap_or(pen.0), i.width.unwrap_or(pen.1));
        match i.strokes.last_mut() {
            Some(s) if !start => {
                if s.2.last() != Some(&p) {
                    s.2.push(p);
                }
            }
            _ => i.strokes.push((c, w, vec![p])),
        }
        true
    })
}

/// Moves on at every ink change: the draw loop compares it.
pub fn ink_gen() -> u64 {
    INK.lock().unwrap().0
}

/// Run-time images (`ui image-ram`): kept in RAM, never written to oet-data, drawn by every `image`
/// widget of that name in place of its images/ file. The counter moves on at every change.
type Img = Arc<(usize, usize, Vec<u16>)>;
static RAM_IMAGES: Mutex<(u64, BTreeMap<String, Img>)> = Mutex::new((0, BTreeMap::new()));
const MAX_RAM_IMAGES: usize = 16 << 20;

pub fn ram_image(name: &str) -> Option<Img> {
    RAM_IMAGES.lock().unwrap().1.get(name).cloned()
}

pub fn ram_images_gen() -> u64 {
    RAM_IMAGES.lock().unwrap().0
}

/// Sets (Some) or drops (None) a run-time image.
pub fn set_ram_image(name: &str, img: Option<(usize, usize, Vec<u16>)>) -> Result<(), String> {
    let mut g = RAM_IMAGES.lock().unwrap();
    let held: usize = g.1.iter().filter(|(n, _)| *n != name).map(|(_, i)| i.2.len() * 2).sum();
    match img {
        Some(i) if held + i.2.len() * 2 > MAX_RAM_IMAGES => return Err(format!("run-time images would be over {} MiB", MAX_RAM_IMAGES >> 20)),
        Some(i) => g.1.insert(name.into(), Arc::new(i)),
        None => g.1.remove(name),
    };
    g.0 += 1;
    drop(g);
    crate::backend::display::wake();
    Ok(())
}

/// A layout text with its images taken from `dir`/images.
pub fn parse_in(dir: &str, src: &str) -> Result<Layout, Error> {
    parse(src, &ids(), &|n| image_in(dir, n))
}

/// Where a layout came from (a path, `builtin` or `preview`), and its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub path: String,
    pub text: String,
}

/// The source of the layout on screen, and of the one loaded at boot (`ui reset`).
static SOURCE: Mutex<Option<(Source, Source)>> = Mutex::new(None);

pub fn source(boot: bool) -> Source {
    let g = SOURCE.lock().unwrap();
    let b = || Source { path: "builtin".into(), text: BUILTIN.into() };
    g.as_ref().map_or_else(b, |s| if boot { s.1.clone() } else { s.0.clone() })
}

/// Puts `l` on screen and remembers where it came from; `boot` also makes it the `ui reset` target.
pub fn show(l: Layout, s: Source, boot: bool) {
    let mut g = SOURCE.lock().unwrap();
    let b = match g.take() {
        Some((_, b)) if !boot => b,
        None if !boot => Source { path: "builtin".into(), text: BUILTIN.into() },
        _ => s.clone(),
    };
    *g = Some((s, b));
    install(l);
}

/// Whether a layout text draws images/<name>.img.
pub fn uses_image(src: &str, name: &str) -> bool {
    src.lines().filter_map(|l| tokens(l).ok()).any(|(w, k)| w == "image" && k.get("name").map(String::as_str) == Some(name))
}

/// A layout problem shown in red at the bottom of the screen for NOTICE_FOR.
static NOTICE: Mutex<Option<(String, Instant)>> = Mutex::new(None);
const NOTICE_FOR: Duration = Duration::from_secs(10);

pub fn notice() -> Option<String> {
    NOTICE.lock().unwrap().as_ref().filter(|n| n.1.elapsed() < NOTICE_FOR).map(|n| n.0.clone())
}

/// The boot layout from `dir` (oet-data/oetd): ui.conf, else ui.conf.prev, else the built-in one.
/// A file that exists but does not parse is reported on the console and on the screen.
pub fn load(dir: &str) -> (Layout, Source) {
    for name in ["ui.conf", "ui.conf.prev"] {
        let path = format!("{dir}/{name}");
        let err = match fs::read_to_string(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => e.to_string(),
            Ok(text) => match parse_in(dir, &text) {
                Ok(l) => {
                    println!("OETD ui source {path}");
                    return (l, Source { path, text });
                }
                Err(e) => e.to_string(),
            },
        };
        println!("OETD ui error {path} {err}");
        *NOTICE.lock().unwrap() = Some((format!("{name} {err}"), Instant::now()));
    }
    println!("OETD ui source builtin");
    (builtin(), source(true))
}

/// One top-level scalar field of a flat JSON object written by oetd: strings unquoted.
pub fn json_field(json: &str, field: &str) -> Option<String> {
    let (mut depth, mut in_str, mut esc) = (0, false, false);
    let b = json.as_bytes();
    let key = format!("\"{field}\":");
    for i in 0..b.len() {
        let ch = b[i];
        if in_str {
            match (esc, ch) {
                (true, _) => esc = false,
                (_, b'\\') => esc = true,
                (_, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match ch {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b'"' if depth == 1 && json[i..].starts_with(&key) => {
                let v = json[i + key.len()..].trim_start();
                return if let Some(s) = v.strip_prefix('"') {
                    let mut o = String::new();
                    let mut c = s.chars();
                    while let Some(ch) = c.next() {
                        match ch {
                            '"' => return Some(o),
                            '\\' => match c.next()? {
                                'n' => o.push('\n'),
                                'u' => o.push(char::from_u32(u32::from_str_radix(&c.by_ref().take(4).collect::<String>(), 16).ok()?)?),
                                e => o.push(e),
                            },
                            ch => o.push(ch),
                        }
                    }
                    None
                } else {
                    let end = v.find([',', '}', ']']).unwrap_or(v.len());
                    Some(v[..end].trim().to_string()).filter(|s| !s.is_empty() && !s.starts_with(['{', '[']))
                };
            }
            b'"' => in_str = true,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sample(name: &str) -> Layout {
        let src = fs::read_to_string(format!("{}/tests/ui/ok/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        parse(&src, &ids(), &|_| None).unwrap()
    }

    #[test]
    fn variables_and_conditions() {
        let mut c = Ctx::default();
        c.vars.insert("name".into(), "Ana".into());
        c.vars.insert("off".into(), "0".into());
        assert_eq!(c.subst("Bonjour {name}{missing} {not a var} {Name} {"), "Bonjour Ana {not a var} {Name} {");
        let cond = |var: &str, neg| Some(Cond { var: var.into(), neg });
        assert!(c.truth(&cond("name", false), false) && !c.truth(&cond("name", true), false));
        assert!(!c.truth(&cond("off", false), true) && !c.truth(&cond("unset", false), true));
        assert!(c.truth(&None, true) && !c.truth(&None, false));
    }

    #[test]
    fn pages_visibility_and_disabled_taps() {
        let l = sample("pages.conf");
        assert_eq!(l.pages, ["home", "more"]);
        let (home, more) = (Ctx { page: Some(0), ..Ctx::default() }, Ctx { page: Some(1), ..Ctx::default() });
        assert_eq!(l.hit_in(300, 950, &home).map(|h| h.1), Some("page more"));
        assert_eq!(l.hit_in(300, 950, &more).map(|h| h.1), Some("page home"));
        assert_eq!(l.hit_in(300, 840, &home), None, "ring_ok unset: disabled, the touch is swallowed");
        let mut on = home.clone();
        on.vars.insert("ring_ok".into(), "1".into());
        assert_eq!(l.hit_in(300, 840, &on).map(|h| h.1), Some("event ring"));
        assert_eq!(l.hit_in(300, 840, &more), None, "home's button is not on page more");
        assert!(l.visible(0, &more), "a widget above the first page is on every page");
        let mut hide = more.clone();
        hide.vars.insert("hide".into(), "yes".into());
        assert!(l.visible(4, &more) && !l.visible(4, &hide), "show=!hide");
    }

    const IDS: &[&str] = &["camera", "temp", "lights", "speaker"];

    fn img(name: &str) -> Option<(usize, usize, Vec<u16>)> {
        (name == "logo").then(|| (10, 4, vec![0x8000; 40]))
    }

    #[test]
    fn builtin_parses() {
        let l = builtin();
        assert_eq!(l.widgets.len(), 15);
        assert_eq!(l.video, Some((131, 0, 338, 600)));
    }

    #[test]
    fn samples_in_tests_ui() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ui");
        let mut n = 0;
        for e in fs::read_dir(format!("{dir}/ok")).unwrap() {
            let p = e.unwrap().path();
            let r = parse(&fs::read_to_string(&p).unwrap(), IDS, &img);
            assert!(r.is_ok(), "{}: {:?}", p.display(), r.err());
            n += 1;
        }
        // bad/*.conf: the first line says `# line N: <part of the reason>`.
        for e in fs::read_dir(format!("{dir}/bad")).unwrap() {
            let p = e.unwrap().path();
            let src = fs::read_to_string(&p).unwrap();
            let want = src.lines().next().unwrap().strip_prefix("# line ").unwrap();
            let (line, reason) = want.split_once(": ").unwrap();
            let got = parse(&src, IDS, &img).expect_err(&p.display().to_string());
            assert_eq!(got.0.to_string(), line, "{}: {got}", p.display());
            assert!(got.1.contains(reason), "{}: {got}", p.display());
            n += 1;
        }
        assert!(n >= 20, "only {n} samples");
    }

    #[test]
    fn hit_topmost_and_untappable() {
        let src = "oetd-ui 1\nvideo none\nbutton x=0 y=0 w=100 h=100 text=a tap=\"set lights cycle\"\n\
                   button x=50 y=50 w=100 h=100 text=b tap=\"set speaker tone 1000 500\"\n\
                   label x=0 y=200 w=100 h=100 text=c\ntile id=temp x=0 y=400 w=100 h=100\n";
        let l = parse(src, IDS, &img).unwrap();
        assert_eq!(l.hit(10, 10), Some((0, "set lights cycle")));
        assert_eq!(l.hit(60, 60), Some((1, "set speaker tone 1000 500")));
        assert_eq!(l.hit(10, 210), None);
        assert_eq!(l.hit(10, 410), None); // tile without tap
        assert_eq!(l.hit(-1, 10), None);
        assert_eq!(l.hit(599, 1023), None);
    }

    #[test]
    fn strings_and_colors() {
        let l = parse("oetd-ui 1 # c\nvideo none\nlabel x=0 y=0 w=600 h=40 text=\"Sonnez \\\"ici\\\"\\nmerci\" color=#ff0000\n", IDS, &img).unwrap();
        let Kind::Label(t) = &l.widgets[0].kind else { panic!() };
        assert_eq!(t.text, "Sonnez \"ici\"\nmerci");
        assert_eq!(t.color, 0x8000 | 31 << 10);
    }

    #[test]
    fn image_header() {
        let mut b = vec![2, 0, 0, 0, 1, 0, 0, 0];
        b.extend([0x00, 0x80, 0x1f, 0x00]);
        assert_eq!(decode_image(&b), Some((2, 1, vec![0x8000, 0x001f])));
        assert_eq!(decode_image(&b[..10]), None);
        assert_eq!(decode_image(&[0; 8]), None);
    }

    #[test]
    fn load_falls_back() {
        let d = std::env::temp_dir().join(format!("oetd-load-{}", std::process::id()));
        let dir = d.to_str().unwrap();
        fs::create_dir_all(format!("{dir}/images")).unwrap();
        assert_eq!(load(dir).0, builtin()); // nothing there: no notice
        assert_eq!(notice(), None);
        fs::write(format!("{dir}/ui.conf.prev"), "oetd-ui 1\nvideo none\nimage x=0 y=0 name=dot\n").unwrap();
        fs::write(format!("{dir}/images/dot.img"), [1, 0, 0, 0, 1, 0, 0, 0, 0, 0x80]).unwrap();
        fs::write(format!("{dir}/ui.conf"), "oetd-ui 1\ncircle\n").unwrap();
        let (l, src) = load(dir);
        assert_eq!(l.video, None, "ui.conf.prev was used");
        assert!(src.path.ends_with("/ui.conf.prev"));
        assert!(uses_image(&src.text, "dot") && !uses_image(&src.text, "do"));
        assert_eq!(notice().as_deref(), Some("ui.conf line 2: unknown widget circle"));
        fs::write(format!("{dir}/ui.conf"), "oetd-ui 1\nvideo x=0 y=0\n").unwrap();
        assert_eq!(load(dir).0.video, Some((0, 0, 338, 600)));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn json_fields() {
        let j = r#"{"celsius":47.5,"name":"a\"b","n":{"celsius":1},"ok":true,"list":[1,2]}"#;
        assert_eq!(json_field(j, "celsius").as_deref(), Some("47.5"));
        assert_eq!(json_field(j, "name").as_deref(), Some("a\"b"));
        assert_eq!(json_field(j, "ok").as_deref(), Some("true"));
        assert_eq!(json_field(j, "n"), None);
        assert_eq!(json_field(j, "list"), None);
        assert_eq!(json_field(j, "missing"), None);
    }
}
