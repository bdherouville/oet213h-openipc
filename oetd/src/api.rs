// Text requests in, JSON lines out. See docs/spec/README.md.
use crate::{
    backend, data,
    layout::{self, Source},
    spec::SPEC,
    state::State,
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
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

/// A `set` value as JSON: numbers and literals stay raw, anything else becomes a string.
pub fn value_json(v: &str) -> String {
    if v == "true" || v == "false" || v == "null" || v.parse::<f64>().is_ok_and(|f| f.is_finite()) {
        v.into()
    } else {
        esc(v)
    }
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
    if s.len() % 4 != 0 {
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

fn err(m: &str) -> String {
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
        ("get" | "set", Some(id), _) if !known(id) => err(&format!("unknown id {id}")),
        ("get" | "set", ..) => err("usage: get <id> | set <id> <value>"),
        ("", ..) => err("empty request"),
        (c, ..) => err(&format!("unknown request {c}")),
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
        ("preview", Some(t)) => match unesc(t).map(|text| (layout::parse_in(dir, &text), text)) {
            Err(e) => Err(e),
            Ok((Err(e), _)) => return format!("{{\"ok\":false,\"line\":{},\"error\":{}}}", e.0, esc(&e.1)),
            Ok((Ok(l), text)) => {
                layout::show(l, Source { path: "preview".into(), text }, false);
                Ok(())
            }
        },
        ("reset", None) => show(layout::source(true)),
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
        ("image-delete", Some(n)) if !layout::name_ok(n) => Err(format!("name {n}: expected [a-z0-9_-]{{1,32}}")),
        ("image-delete", Some(n)) => {
            let texts = [Some(layout::source(false).text), fs::read_to_string(format!("{dir}/ui.conf")).ok(), fs::read_to_string(format!("{dir}/ui.conf.prev")).ok()];
            if texts.iter().flatten().any(|t| layout::uses_image(t, n)) {
                Err(format!("image {n} is used by the current layout, ui.conf or ui.conf.prev"))
            } else {
                data::with_rw(|d| fs::remove_file(format!("{d}/{}", img(n))).map_err(|e| format!("{}: {e}", img(n))))
            }
        }
        _ => Err("usage: ui get [prev] | preview <text> | reset | save | images | image <name> <base64> | image-delete <name>".into()),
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

fn conn(s: UnixStream, st: Arc<State>) {
    let mut out = s.try_clone().unwrap();
    for line in BufReader::new(s).lines().map_while(Result::ok) {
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
        assert_eq!(value_json("12.5"), "12.5");
        assert_eq!(value_json("red"), "\"red\"");
        assert_eq!(value_json("a\"b"), "\"a\\\"b\"");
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
        assert_eq!(unbase64("aG=U"), None);
    }

    #[test]
    fn ui_requests() {
        let st = State::default();
        // A path in an image name never reaches the disk: the name check comes first.
        for n in ["../x", "a/b", "", "UP"] {
            assert!(ui("image", Some(&format!("{n} AAAA")), &st).contains("expected [a-z0-9_-]"), "{n}");
            assert!(ui("image-delete", Some(n), &st).contains("\"ok\":false"), "{n}");
        }
        assert_eq!(ui("preview", Some(r"oetd-ui 1\ncircle"), &st), "{\"ok\":false,\"line\":2,\"error\":\"unknown widget circle\"}");
        assert_eq!(ui("preview", Some(r"oetd-ui 1\nvideo none"), &st), "{\"ok\":true}");
        let g = ui("get", None, &st);
        assert_eq!(g, "{\"ok\":true,\"source\":\"preview\",\"saved\":false,\"text\":\"oetd-ui 1\\nvideo none\"}");
        assert_eq!(layout::current().1.video, None);
        assert_eq!(st.get("ui").as_deref(), Some("{\"source\":\"preview\",\"saved\":false}"));
        assert!(ui("save", None, &st).contains("\"ok\":false"), "no oet-data on the host");
        assert_eq!(ui("reset", None, &st), "{\"ok\":true}");
        assert_eq!(layout::source(false).path, "builtin");
        assert!(ui("bogus", None, &st).contains("usage: ui get"));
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
        let _ = std::fs::remove_dir_all(dir);
    }
}
