// Text requests in, JSON lines out. See docs/spec/README.md.
use crate::{
    backend, data,
    layout::{self, Source},
    spec::SPEC,
    state::State,
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    sync::Arc,
    thread,
};

pub fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            '\n' => o += "\\n",
            '\r' => o += "\\r",
            '\t' => o += "\\t",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// The inverse of esc(), without the quotes: how layout text travels on one request line.
pub fn unesc(s: &str) -> Result<String, String> {
    let mut o = String::new();
    let mut c = s.chars();
    while let Some(ch) = c.next() {
        if ch != '\\' {
            o.push(ch);
            continue;
        }
        o.push(match c.next() {
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('"') => '"',
            Some('\\') => '\\',
            Some('u') => {
                let h: String = c.by_ref().take(4).collect();
                u32::from_str_radix(&h, 16).ok().filter(|_| h.len() == 4).and_then(char::from_u32).ok_or(format!("bad escape \\u{h}"))?
            }
            e => return Err(format!("bad escape \\{}", e.map_or(String::new(), String::from))),
        });
    }
    Ok(o)
}

/// Standard base64 with padding, as the editor sends images.
pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let val = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let s = s.trim().as_bytes();
    if !s.len().is_multiple_of(4) {
        return None;
    }
    let mut o = Vec::with_capacity(s.len() / 4 * 3);
    for (i, q) in s.chunks(4).enumerate() {
        let pad = q.iter().rev().take_while(|&&b| b == b'=').count();
        if pad > 2 || (pad > 0 && i + 1 != s.len() / 4) {
            return None;
        }
        let n = q[..4 - pad].iter().try_fold(0u32, |n, &b| Some(n << 6 | val(b)? as u32))? << (6 * pad);
        o.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    Some(o)
}

pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &v)| n | (v as u32) << (16 - 8 * i));
        for i in 0..4 {
            o.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

/// Runs of equal pixels as (count, pixel) u16 LE pairs: a layout frame is mostly flat colour.
pub fn rle(px: &[u16]) -> Vec<u8> {
    let mut o = vec![];
    let mut i = 0;
    while i < px.len() {
        let n = px[i..].iter().take(u16::MAX as usize).take_while(|&&p| p == px[i]).count();
        o.extend_from_slice(&(n as u16).to_le_bytes());
        o.extend_from_slice(&px[i].to_le_bytes());
        i += n;
    }
    o
}

/// An RGB555 colour as #rrggbb (each 5-bit channel scaled back to 8 bits).
pub fn hex(c: u16) -> String {
    let ch = |s: u16| (c >> s & 31) * 255 / 31;
    format!("#{:02x}{:02x}{:02x}", ch(10), ch(5), ch(0))
}

pub fn err(m: &str) -> String {
    format!("{{\"ok\":false,\"error\":{}}}", esc(m))
}

fn known(id: &str) -> bool {
    SPEC.iter().any(|s| s.0 == id)
}

/// Answers one request line; `subscribe` is handled by the connection loop.
pub fn reply(line: &str, st: &Arc<State>) -> String {
    let mut w = line.trim().splitn(3, ' ');
    match (w.next().unwrap_or(""), w.next(), w.next()) {
        ("describe", None, _) => {
            let l: Vec<String> = SPEC
                .iter()
                .map(|s| format!("{{\"id\":{},\"name\":{},\"kind\":{}}}", esc(s.0), esc(s.1), esc(s.2)))
                .collect();
            format!("{{\"ok\":true,\"peripherals\":[{}]}}", l.join(","))
        }
        ("get", Some(id), None) if known(id) => format!(
            "{{\"ok\":true,\"id\":{},\"value\":{}}}",
            esc(id),
            st.get(id).as_deref().unwrap_or("null")
        ),
        ("set", Some(id), Some(v)) if known(id) => match backend::set(id, v, st) {
            Ok(()) => "{\"ok\":true}".into(),
            Err(e) => err(&e),
        },
        ("ui", Some(sub), arg) => ui(sub, arg, st),
        ("ssh", Some(sub), arg) => crate::ssh::request(sub, arg, st),
        ("wifi", Some(sub), arg) => crate::wifi::request(sub, arg, st),
        ("editor", Some(sub), arg) => crate::editor::request(sub, arg, st),
        ("mcp", Some(sub), arg) => crate::mcp::request(sub, arg, st),
        ("service", Some(sub), arg) => crate::service::request(sub, arg),
        ("app", Some(sub), arg) => crate::apps::request(sub, arg, st),
        ("update", Some(sub), arg) => crate::update::request(sub, arg, st),
        ("system", sub, arg) => system(sub, arg, st),
        ("http", Some(m), arg) => crate::http::request(m, arg),
        ("stream", ..) => err(&crate::stream::usage()),
        ("get" | "set", Some(id), _) if !known(id) => err(&format!("unknown id {id}")),
        ("get" | "set", ..) => err("usage: get <id> | set <id> <value>"),
        ("", ..) => err("empty request"),
        (c, ..) => err(&format!("unknown request {c}")),
    }
}

static REBOOTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Safe `system reboot`: refuses while an update is running, replies `{"ok":true}`, then tears down
/// the app, streams and camera (MPP must be idle before reboot), syncs and reboots.
fn system(sub: Option<&str>, arg: Option<&str>, st: &Arc<State>) -> String {
    match (sub, arg) {
        (Some("reboot"), None) => {
            if crate::update::running() {
                return err("an update is currently running");
            }
            if REBOOTING.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return err("reboot already in progress");
            }
            #[cfg(not(test))]
            {
                let st = st.clone();
                thread::spawn(move || {
                    thread::sleep(std::time::Duration::from_millis(150));
                    crate::apps::pause(&st);
                    crate::stream::shutdown();
                    crate::backend::camera::shutdown();
                    let _ = std::process::Command::new("sync").status();
                    let _ = std::process::Command::new("reboot").status();
                });
            }
            #[cfg(test)]
            let _ = st;
            "{\"ok\":true}".into()
        }
        _ => err("usage: system reboot"),
    }
}

fn ui_json(s: &Source, saved: bool) -> String {
    format!("\"source\":{},\"saved\":{saved}", esc(&s.path))
}

/// Whether ui.conf on oet-data holds `text`.
fn saved(text: &str) -> bool {
    fs::read_to_string(format!("{}/ui.conf", data::DIR)).is_ok_and(|t| t == text)
}

/// `ui …` requests (docs/spec/oetd-ui.md §4). Every change is published as `ui`.
fn ui(sub: &str, arg: Option<&str>, st: &State) -> String {
    let dir = data::DIR;
    let img = |n: &str| format!("images/{n}.img");
    let show = |s: Source| layout::parse_in(dir, &s.text).map(|l| layout::show(l, s, false)).map_err(|e| e.to_string());
    let r = match (sub, arg) {
        ("get", None) => {
            let s = layout::source(false);
            return format!("{{\"ok\":true,{},\"text\":{}}}", ui_json(&s, saved(&s.text)), esc(&s.text));
        }
        ("get", Some("prev")) => {
            let path = format!("{dir}/ui.conf.prev");
            let text = fs::read_to_string(&path).ok();
            return format!("{{\"ok\":true,\"source\":{},\"saved\":true,\"text\":{}}}", esc(&path), text.as_deref().map_or("null".into(), esc));
        }
        // The editor's checks and its pixel-exact preview, through the real parser and painter.
        ("check" | "render", Some(t)) => {
            // `ui render page=<name> <text>` draws that page; otherwise the first one.
            let (page, t) = match t.strip_prefix("page=").and_then(|r| r.split_once(' ')) {
                Some((p, rest)) => (Some(p), rest),
                None => (None, t),
            };
            return match unesc(t).map(|text| layout::parse_in(dir, &text)) {
                Err(e) => err(&e),
                Ok(Err(e)) => format!("{{\"ok\":false,\"line\":{},\"error\":{}}}", e.0, esc(&e.1)),
                Ok(Ok(_)) if sub == "check" => "{\"ok\":true}".into(),
                Ok(Ok(l)) => {
                    let mut px = vec![0u16; crate::ui::W * crate::ui::H]; // video band left at 0
                    let recent = std::time::Duration::from_millis(1500);
                    let tile = |id: &str| (st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < recent));
                    let get = |id: &str| st.get(id);
                    let mut c = layout::Ctx { vars: layout::vars(), ..l.first() };
                    if let Some(p) = page {
                        match l.pages.iter().position(|n| n == p) {
                            Some(i) => c.page = Some(i),
                            None => return err(&format!("no page {p} in this layout")),
                        }
                    }
                    crate::ui::render(&mut px, &l, &crate::ui::Live { tile: &tile, get: &get, flash: None, ctx: &c });
                    format!("{{\"ok\":true,\"rle\":\"{}\"}}", base64(&rle(&px)))
                }
            };
        }
        // The camera picture of the band shown, without the widgets drawn over it, every 2nd pixel and row.
        ("video", None) => {
            let l = layout::current().1;
            let (Some(band), Some((w, h, px))) = (l.video_at(&layout::ctx(&l)), crate::ffi::video_grab()) else {
                return "{\"ok\":true,\"px\":null}".into();
            };
            let b: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
            return format!("{{\"ok\":true,\"x\":{},\"y\":{},\"w\":{w},\"h\":{h},\"px\":\"{}\"}}", band.0, band.1, base64(&b));
        }
        ("page", None) => return format!("{{\"ok\":true,\"page\":{},\"pages\":[{}]}}", esc(&layout::page()),
            layout::current().1.pages.iter().map(|p| esc(p)).collect::<Vec<_>>().join(",")),
        ("page", Some(p)) => layout::set_page(p).map(|_| st.set("page", &format!("{{\"name\":{}}}", esc(p)))),
        ("var", Some(a)) => {
            let (n, t) = a.split_once(' ').unwrap_or((a, ""));
            unesc(t).and_then(|t| layout::set_var(n, &t))
        }
        ("vars", None) => {
            let v: Vec<String> = layout::vars().iter().map(|(k, v)| format!("{}:{}", esc(k), esc(v))).collect();
            return format!("{{\"ok\":true,\"vars\":{{{}}}}}", v.join(","));
        }
        ("preview", Some(t)) => match unesc(t).map(|text| (layout::parse_in(dir, &text), text)) {
            Err(e) => Err(e),
            Ok((Err(e), _)) => return format!("{{\"ok\":false,\"line\":{},\"error\":{}}}", e.0, esc(&e.1)),
            Ok((Ok(l), text)) => {
                layout::show(l, Source { path: "preview".into(), text }, false);
                Ok(())
            }
        },
        ("reset", None) => show(layout::source(true)),
        ("save", None) if layout::source(false).path.starts_with("app:") => Err("an app owns the screen: its layout is not the device's ui.conf".into()),
        ("save", None) => {
            let text = layout::source(false).text;
            data::with_rw(|d| data::save_in(d, "ui.conf", text.as_bytes(), true, 0o644)).and_then(|_| show(Source { path: format!("{dir}/ui.conf"), text }))
        }
        ("images", None) => {
            let list: Vec<String> = fs::read_dir(format!("{dir}/images"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?.strip_suffix(".img").filter(|n| layout::name_ok(n))?.to_string();
                    let b = fs::read(e.path()).ok()?;
                    let (w, h, _) = layout::decode_image(&b)?;
                    Some(format!("{{\"name\":{},\"w\":{w},\"h\":{h},\"bytes\":{}}}", esc(&name), b.len()))
                })
                .collect();
            return format!("{{\"ok\":true,\"images\":[{}]}}", list.join(","));
        }
        ("image", Some(a)) => match a.split_once(' ') {
            Some((n, _)) if !layout::name_ok(n) => Err(format!("name {n}: expected [a-z0-9_-]{{1,32}}")),
            Some((n, b64)) => match unbase64(b64) {
                Some(b) if layout::decode_image(&b).is_some() => data::with_rw(|d| data::save_in(d, &img(n), &b, false, 0o644)),
                _ => Err("not a base64 .img (u32 w, u32 h, w*h ARGB1555 pixels)".into()),
            },
            None => Err("usage: ui image <name> <base64>".into()),
        },
        // A run-time image: RAM only, redrawn at once by every `image name=<name>`; no base64 drops it.
        ("image-ram", Some(a)) => match a.split_once(' ').unwrap_or((a, "")) {
            (n, _) if !layout::name_ok(n) => Err(format!("name {n}: expected [a-z0-9_-]{{1,32}}")),
            (n, "") => layout::set_ram_image(n, None),
            (n, b64) => match unbase64(b64).as_deref().and_then(layout::decode_image) {
                Some(i) => layout::set_ram_image(n, Some(i)),
                None => Err("not a base64 .img (u32 w, u32 h, w*h ARGB1555 pixels)".into()),
            },
        },
        // Finger drawing (#10): the strokes of an `ink`, in its own coordinates, with its box on screen.
        ("ink", Some(n)) if layout::name_ok(n) => {
            let l = layout::current().1;
            let c = layout::ctx(&l);
            let bx = l.widgets.iter().enumerate().find(|(i, w)| matches!(&w.kind, layout::Kind::Ink { name, .. } if name == n) && l.visible(*i, &c))
                .or_else(|| l.widgets.iter().enumerate().find(|(_, w)| matches!(&w.kind, layout::Kind::Ink { name, .. } if name == n)))
                .map_or("null".into(), |(_, w)| format!("[{},{},{},{}]", w.x, w.y, w.w, w.h));
            let strokes = layout::ink(n, false, |i| {
                i.strokes.iter().map(|(col, width, pts)| {
                    let p: Vec<String> = pts.iter().map(|(x, y)| format!("[{x},{y}]")).collect();
                    format!("{{\"color\":\"{}\",\"width\":{width},\"points\":[{}]}}", hex(*col), p.join(","))
                }).collect::<Vec<_>>().join(",")
            });
            return format!("{{\"ok\":true,\"box\":{bx},\"strokes\":[{strokes}]}}");
        }
        ("ink-clear", Some(n)) if layout::name_ok(n) => {
            layout::ink(n, true, |i| i.strokes.clear());
            Ok(())
        }
        ("ink-undo", Some(n)) if layout::name_ok(n) => {
            layout::ink(n, true, |i| i.strokes.pop());
            Ok(())
        }
        ("ink-color" | "ink-width", Some(a)) => match a.split_once(' ') {
            Some((n, v)) if layout::name_ok(n) && sub == "ink-color" => layout::parse_color(v).map(|c| layout::ink(n, true, |i| i.color = Some(c))),
            Some((n, v)) if layout::name_ok(n) => match v.parse::<usize>().ok().filter(|w| (1..=64).contains(w)) {
                Some(w) => {
                    layout::ink(n, true, |i| i.width = Some(w));
                    Ok(())
                }
                None => Err(format!("width {v}: expected 1-64")),
            },
            _ => Err(format!("usage: ui {sub} <name> <value>")),
        },
        ("image-delete", Some(n)) if !layout::name_ok(n) => Err(format!("name {n}: expected [a-z0-9_-]{{1,32}}")),
        ("image-delete", Some(n)) => {
            let texts = [Some(layout::source(false).text), fs::read_to_string(format!("{dir}/ui.conf")).ok(), fs::read_to_string(format!("{dir}/ui.conf.prev")).ok()];
            if texts.iter().flatten().any(|t| layout::uses_image(t, n)) {
                Err(format!("image {n} is used by the current layout, ui.conf or ui.conf.prev"))
            } else {
                data::with_rw(|d| fs::remove_file(format!("{d}/{}", img(n))).map_err(|e| format!("{}: {e}", img(n))))
            }
        }
        _ => Err("usage: ui get [prev] | check <text> | render [page=<p>] <text> | video | page [<name>] | var <name> <text> | vars | preview <text> | reset | save | images | image <name> <base64> | image-ram <name> [<base64>] | image-delete <name> | ink <name> | ink-clear <name> | ink-undo <name> | ink-color <name> #rrggbb | ink-width <name> <px>".into()),
    };
    match r {
        Ok(()) => {
            let s = layout::source(false);
            st.set("ui", &format!("{{{}}}", ui_json(&s, saved(&s.text))));
            "{\"ok\":true}".into()
        }
        Err(e) => err(&e),
    }
}

/// The longest request line: `ui image` carries up to 8 MiB of base64.
const MAX_LINE: u64 = 16 << 20;

fn conn(s: UnixStream, st: Arc<State>) {
    let Ok(mut out) = s.try_clone() else { return };
    let mut r = BufReader::new(s);
    let mut line = String::new();
    while matches!((&mut r).take(MAX_LINE).read_line(&mut line), Ok(n) if n > 0) {
        if line.len() as u64 == MAX_LINE && !line.ends_with('\n') {
            let _ = writeln!(out, "{}", err("request line over 16 MiB"));
            return;
        }
        if let Some(arg) = line.trim().strip_prefix("stream ") {
            match crate::stream::open(arg, &st) {
                Ok(s) => {
                    let _ = writeln!(out, "{{\"ok\":true}}"); // if the client is gone, run() ends at once
                    crate::stream::run(s, r, out, &st)
                }
                Err(e) => {
                    let _ = writeln!(out, "{}", err(&e));
                }
            }
            return;
        }
        if line.trim() == "subscribe" {
            let rx = st.subscribe();
            if writeln!(out, "{{\"ok\":true}}").is_err() {
                return;
            }
            while let Ok((id, v)) = rx.recv() {
                if writeln!(out, "{{\"id\":{},\"value\":{}}}", esc(&id), v).is_err() {
                    return;
                }
            }
            return;
        }
        if writeln!(out, "{}", reply(&line, &st)).is_err() {
            return;
        }
        line.clear();
    }
}

pub fn serve(l: UnixListener, st: Arc<State>) {
    for s in l.incoming().flatten() {
        let st = st.clone();
        thread::spawn(move || conn(s, st));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping() {
        assert_eq!(esc("a\"b\\c\n\t\u{1}é"), "\"a\\\"b\\\\c\\n\\t\\u0001é\"");
    }

    #[test]
    fn decoding() {
        assert_eq!(unesc(r#"a\nb\"c\\d\u00e9"#).unwrap(), "a\nb\"c\\dé");
        assert!(unesc(r"a\q").is_err() && unesc(r"\u12").is_err());
        let e = esc("oetd-ui 1\nlabel text=\"É\\\"");
        assert_eq!(unesc(&e[1..e.len() - 1]).unwrap(), "oetd-ui 1\nlabel text=\"É\\\"");
        assert_eq!(unbase64("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(unbase64("aGVsbG8h"), Some(b"hello!".to_vec()));
        assert_eq!(unbase64("aGU="), Some(b"he".to_vec()));
        assert_eq!(unbase64(""), Some(vec![]));
        assert_eq!(unbase64("aGV"), None);
        assert_eq!(unbase64("a=GU"), None);
        for b in [&b""[..], b"h", b"he", b"hel", b"hello!", &[0xff, 0, 0x80, 7]] {
            assert_eq!(unbase64(&base64(b)).as_deref(), Some(b), "{b:?}");
        }
        assert_eq!(base64(b"hello"), "aGVsbG8=");
        let px = [5u16, 5, 5, 0x8000];
        assert_eq!(rle(&px), [3, 0, 5, 0, 1, 0, 0, 0x80]);
        let long = vec![7u16; 70000];
        assert_eq!(rle(&long), [0xff, 0xff, 7, 0, 0x71, 0x11, 7, 0]); // 65535 + 4465
        assert_eq!(unbase64("aG=U"), None);
    }

    #[test]
    fn ui_requests() {
        let _screen = layout::TEST_SCREEN.lock().unwrap();
        let st = State::default();
        // A path in an image name never reaches the disk: the name check comes first.
        for n in ["../x", "a/b", "", "UP"] {
            assert!(ui("image", Some(&format!("{n} AAAA")), &st).contains("expected [a-z0-9_-]"), "{n}");
            assert!(ui("image-delete", Some(n), &st).contains("\"ok\":false"), "{n}");
        }
        assert_eq!(ui("check", Some(r"oetd-ui 1\ncircle"), &st), "{\"ok\":false,\"line\":2,\"error\":\"unknown widget circle\"}");
        assert_eq!(ui("check", Some(r"oetd-ui 1\nvideo none"), &st), "{\"ok\":true}");
        let r = ui("render", Some(r"oetd-ui 1\nvideo none\nscreen bg=#ff0000"), &st);
        assert!(r.contains("\"ok\":false"), "screen after video is refused: {r}");
        let r = ui("render", Some(r"oetd-ui 1\nscreen bg=#ff0000\nvideo none"), &st);
        let b = unbase64(r.strip_prefix("{\"ok\":true,\"rle\":\"").unwrap().strip_suffix("\"}").unwrap()).unwrap();
        let red = crate::ui::rgb555(255, 0, 0).to_le_bytes();
        assert_eq!(b.len(), 40, "600*1024 red pixels = 10 runs");
        assert!(b.chunks(4).all(|r| r[2..] == red));
        assert_eq!(ui("preview", Some(r"oetd-ui 1\ncircle"), &st), "{\"ok\":false,\"line\":2,\"error\":\"unknown widget circle\"}");
        assert_eq!(ui("preview", Some(r"oetd-ui 1\nvideo none"), &st), "{\"ok\":true}");
        let g = ui("get", None, &st);
        assert_eq!(g, "{\"ok\":true,\"source\":\"preview\",\"saved\":false,\"text\":\"oetd-ui 1\\nvideo none\"}");
        assert_eq!(layout::current().1.video, None);
        assert_eq!(st.get("ui").as_deref(), Some("{\"source\":\"preview\",\"saved\":false}"));
        assert!(ui("save", None, &st).contains("\"ok\":false"), "no oet-data on the host");
        let text = "oetd-ui 1\nvideo none".to_string();
        layout::show(layout::parse_in(data::DIR, &text).unwrap(), Source { path: "app:x".into(), text }, false);
        assert!(ui("save", None, &st).contains("an app owns the screen"));
        assert_eq!(ui("reset", None, &st), "{\"ok\":true}");
        assert_eq!(layout::source(false).path, "builtin");
        assert!(ui("bogus", None, &st).contains("usage: ui get"));
        // Pages and variables.
        assert_eq!(ui("var", Some(r"title Hello\nworld"), &st), "{\"ok\":true}");
        assert!(ui("vars", None, &st).contains("\"title\":\"Hello\\nworld\""));
        assert!(ui("var", Some("Bad x"), &st).contains("expected [a-z0-9_]"));
        let pages = r"oetd-ui 1\nvideo none\npage a\npage b";
        assert_eq!(ui("preview", Some(pages), &st), "{\"ok\":true}");
        assert_eq!(ui("page", None, &st), "{\"ok\":true,\"page\":\"a\",\"pages\":[\"a\",\"b\"]}");
        assert_eq!(ui("page", Some("b"), &st), "{\"ok\":true}");
        assert!(ui("page", Some("c"), &st).contains("no page c"));
        assert!(ui("render", Some(&format!("page=b {pages}")), &st).starts_with("{\"ok\":true,\"rle\""));
        assert!(ui("render", Some(&format!("page=zz {pages}")), &st).contains("no page zz"));
        assert_eq!(ui("reset", None, &st), "{\"ok\":true}");
    }

    #[test]
    fn socket_round_trip() {
        let dir = std::env::temp_dir().join(format!("oetd-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.sock");
        let st = Arc::new(State::default());
        let l = UnixListener::bind(&path).unwrap();
        let st2 = st.clone();
        thread::spawn(move || serve(l, st2));

        let c = UnixStream::connect(&path).unwrap();
        let mut w = c.try_clone().unwrap();
        let mut r = BufReader::new(c);
        let mut ask = |q: &str| {
            writeln!(w, "{q}").unwrap();
            let mut a = String::new();
            r.read_line(&mut a).unwrap();
            a.trim().to_string()
        };
        let d = ask("describe");
        assert!(d.starts_with("{\"ok\":true,\"peripherals\":[{\"id\":\""), "{d}");
        for s in SPEC {
            assert!(d.contains(&format!("\"id\":\"{}\"", s.0)));
        }
        assert_eq!(ask("get rtc"), "{\"ok\":true,\"id\":\"rtc\",\"value\":null}");
        assert!(ask("set rtc hello world").starts_with("{\"ok\":false,\"error\":\"usage"));
        assert_eq!(ask("set temp 1"), "{\"ok\":false,\"error\":\"temp is read-only\"}");
        st.set("rtc", "{\"valid\":true}");
        assert_eq!(ask("get rtc"), "{\"ok\":true,\"id\":\"rtc\",\"value\":{\"valid\":true}}");
        assert_eq!(ask("get nope"), "{\"ok\":false,\"error\":\"unknown id nope\"}");
        assert!(ask("bogus").contains("\"ok\":false"));
        assert!(ask("stream").contains("usage: stream pcm"));
        assert!(ask("service list").starts_with("{\"ok\":true,\"services\":"));

        // A refused stream answers in JSON, then closes the connection.
        let c2 = UnixStream::connect(&path).unwrap();
        writeln!(&c2, "stream pcm duplex 8000").unwrap();
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut &c2, &mut rest).unwrap();
        assert_eq!(rest, "{\"ok\":false,\"error\":\"audio open failed\"}\n");

        let s = UnixStream::connect(&path).unwrap();
        let mut sw = s.try_clone().unwrap();
        let mut sr = BufReader::new(s);
        writeln!(sw, "subscribe").unwrap();
        let mut a = String::new();
        sr.read_line(&mut a).unwrap();
        assert_eq!(a.trim(), "{\"ok\":true}");
        st.set("temp", "{\"celsius\":46.2}");
        a.clear();
        sr.read_line(&mut a).unwrap();
        assert_eq!(a.trim(), "{\"id\":\"temp\",\"value\":{\"celsius\":46.2}}");
        // A line over the cap is refused in JSON, then the connection closes.
        let big = UnixStream::connect(&path).unwrap();
        let mut bw = big.try_clone().unwrap();
        thread::spawn(move || {
            let _ = bw.write_all(&vec![b'a'; MAX_LINE as usize]);
        });
        let mut rest = String::new();
        let _ = std::io::Read::read_to_string(&mut &big, &mut rest);
        assert!(rest.contains("over 16 MiB"), "{rest}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn system_reboot_refusal_and_dispatch() {
        let st = Arc::new(State::default());
        assert!(reply("system", &st).contains("usage: system reboot"));
        assert!(reply("system bogus", &st).contains("usage: system reboot"));
        assert!(reply("system reboot now", &st).contains("usage: system reboot"));
        {
            let _guard = crate::update::lock_for_test();
            let r = reply("system reboot", &st);
            assert!(r.contains("\"ok\":false") && r.contains("update"), "{r}");
        }
        REBOOTING.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(reply("system reboot", &st), "{\"ok\":true}");
        assert!(reply("system reboot", &st).contains("already in progress"));
        REBOOTING.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    #[test]
    fn all_sensors_and_actuators_contract_covered() {
        let _screen = layout::TEST_SCREEN.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("oetd-contract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("contract.sock");
        let st = Arc::new(State::default());
        let l = UnixListener::bind(&path).unwrap();
        let st2 = st.clone();
        thread::spawn(move || serve(l, st2));

        let c = UnixStream::connect(&path).unwrap();
        let mut w = c.try_clone().unwrap();
        let mut r = BufReader::new(c);
        let mut ask = |q: &str| {
            writeln!(w, "{q}").unwrap();
            let mut a = String::new();
            r.read_line(&mut a).unwrap();
            a.trim().to_string()
        };

        // 1) Every enabled peripheral from docs/spec/INDEX.md must be present in `describe`.
        const ALL_PERIPHERALS: [&str; 18] = [
            "camera", "touch", "display", "mic", "speaker",
            "buzzer", "lights", "status-led", "rfid", "temp",
            "rtc", "storage", "network", "backlight", "usb",
            "lock", "door-contact", "button-open",
        ];
        let desc = ask("describe");
        assert!(desc.starts_with("{\"ok\":true,\"peripherals\":["), "{desc}");
        assert_eq!(SPEC.len(), ALL_PERIPHERALS.len());
        for id in ALL_PERIPHERALS {
            assert!(desc.contains(&format!("\"id\":\"{id}\"")), "missing {id} in describe: {desc}");
            // `get <id>` returns null before publication, then reflects published state.
            assert_eq!(ask(&format!("get {id}")), format!("{{\"ok\":true,\"id\":\"{id}\",\"value\":null}}"));
            let sample = format!("{{\"sensor\":\"{id}\",\"ok\":true}}");
            st.set(id, &sample);
            assert_eq!(ask(&format!("get {id}")), format!("{{\"ok\":true,\"id\":\"{id}\",\"value\":{sample}}}"));
            // Missing value argument is refused cleanly.
            assert!(ask(&format!("set {id}")).contains("usage: get <id> | set <id> <value>"), "{id}");
        }

        // 2) Read-only sensors refuse `set <id> <value>` with `<id> is read-only`.
        for id in ["touch", "rfid", "temp", "storage", "network", "door-contact", "button-open"] {
            assert_eq!(ask(&format!("set {id} 1")), format!("{{\"ok\":false,\"error\":\"{id} is read-only\"}}"));
        }

        // 3) Writable actuators/peripherals exercise dispatch & invalid-argument refusal paths.
        for (req, expected_substr) in [
            ("set camera bogus", "usage: stream on|off"),
            ("set camera antiflicker 99", "usage: antiflicker 50|60|off|cycle"),
            ("set display bogus", "usage: test"),
            ("set mic gain 99", "usage: gain <0..30>"),
            ("set speaker bogus", "usage: tone <hz> <ms> | volume <db>"),
            ("set buzzer bogus", "usage: beep"),
            ("set lights bogus", "usage: white 0|1 | ir 0|1 | cycle"),
            ("set status-led bogus", "usage: red | green | blue | default | cycle"),
            ("set rtc not-a-date", "usage: 2026-10-25T10:01:44Z"),
            ("set backlight bogus", "usage: on | off | off <1-60>"),
            ("set backlight off 999", "expected 1-60 seconds"),
            ("set usb bogus", "usage: mount | unmount"),
            ("set lock bogus", "usage: pulse [<200-10000>] | off"),
            ("set lock on", "refused"),
            ("set lock pulse 199", "expected 200-10000 ms"),
            ("set lock pulse 10001", "expected 200-10000 ms"),
        ] {
            let resp = ask(req);
            assert!(resp.starts_with("{\"ok\":false,") && resp.contains(expected_substr), "{req} -> {resp}");
        }
        // Valid in-memory actuator `set` commands succeed cleanly on host.
        assert_eq!(ask("set display test"), "{\"ok\":true}");
        assert_eq!(ask("set mic gain 20"), "{\"ok\":true}");
        assert_eq!(ask("set speaker volume -12"), "{\"ok\":true}");

        // 4) Platform control namespaces: wifi, update, system, ui, app.
        let ws = ask("wifi status");
        assert!(ws.starts_with("{\"ok\":true,\"value\":{"), "wifi status -> {ws}");
        assert!(ws.contains("\"iface\":\"wlan0\""), "wifi status -> {ws}");

        // `wifi scan`: without a wlan0 dongle on host, returns a clean error JSON; with one, returns ok JSON.
        if !std::path::Path::new("/sys/class/net/wlan0").exists() {
            let wscan = ask("wifi scan");
            assert!(wscan.starts_with("{\"ok\":false,") && wscan.contains("wlan0"), "wifi scan -> {wscan}");
        }
        // `wifi connect` validation paths.
        assert!(ask("wifi connect").contains("usage: wifi"));
        assert!(ask("wifi connect MyWifi short").contains("psk must be empty"));
        assert!(ask("wifi connect json {\"psk\":\"12345678\"}").contains("missing json ssid"));
        assert!(ask("wifi bogus").contains("usage: wifi"));
        // `wifi forget` dispatches cleanly and returns status JSON.
        let wf = ask("wifi forget");
        assert!(wf.starts_with("{\"ok\":true,\"value\":{"), "wifi forget -> {wf}");

        // `update`: get and invalid subcommand refusal.
        let ug = ask("update get");
        assert!(ug.starts_with("{\"ok\":true,\"value\":{"), "update get -> {ug}");
        assert!(ask("update bogus").contains("usage: update"));

        // `system`: invalid subcommand refusal (reboot itself is covered in `system_reboot_refusal_and_dispatch`).
        assert!(ask("system bogus").contains("usage: system reboot"));

        // `ui`: get, vars, page, and invalid subcommand refusal.
        assert!(ask("ui get").starts_with("{\"ok\":true,\"source\":"));
        assert!(ask("ui vars").starts_with("{\"ok\":true,\"vars\":{"));
        assert!(ask("ui page").starts_with("{\"ok\":true,\"page\":"));
        assert!(ask("ui bogus").contains("usage: ui get"));

        // `app`: list and invalid subcommand refusal.
        assert!(ask("app list").starts_with("{\"ok\":true,\"apps\":["));
        assert!(ask("app bogus").contains("usage: app"));

        let _ = std::fs::remove_dir_all(dir);
    }
}
