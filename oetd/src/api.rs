// Text requests in, JSON lines out. See docs/spec/README.md.
use crate::{backend, spec::SPEC, state::State};
use std::{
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
        ("get" | "set", Some(id), _) if !known(id) => err(&format!("unknown id {id}")),
        ("get" | "set", ..) => err("usage: get <id> | set <id> <value>"),
        ("", ..) => err("empty request"),
        (c, ..) => err(&format!("unknown request {c}")),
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
