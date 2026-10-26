// The MCP server (docs/spec/oetd-mcp.md): `oetd mcp`, MCP Streamable HTTP on :8080/mcp with a bearer
// token, run and restarted by oetd while oet-data/oetd/mcp.conf holds one. It is a client of
// /run/oetd.sock like any app: every tool is one socket request.
use crate::{
    api::{base64, esc, unbase64},
    data,
    state::State,
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    os::unix::net::UnixStream,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::Duration,
};

const CONF: &str = "mcp.conf";
pub const PORT: u16 = 8080;

// ---- In oetd: `mcp …` requests and the supervisor (the same pattern as editor.rs). ----

static ON: AtomicBool = AtomicBool::new(false);
static SUPERVISED: AtomicBool = AtomicBool::new(false);
static PID: AtomicU32 = AtomicU32::new(0);

fn token() -> Option<String> {
    let c = fs::read_to_string(format!("{}/{CONF}", data::DIR)).ok()?;
    c.lines().find_map(|l| l.strip_prefix("token=")).filter(|t| t.len() == 32).map(String::from)
}

fn start() {
    ON.store(true, Ordering::SeqCst);
    if SUPERVISED.swap(true, Ordering::SeqCst) {
        kill(); // a new token: the supervisor starts the server again, which reads it
        return;
    }
    thread::spawn(|| {
        while ON.load(Ordering::SeqCst) {
            let exe = std::env::current_exe().unwrap_or_else(|_| "/usr/sbin/oetd".into());
            match Command::new(exe).arg("mcp").stdin(Stdio::null()).spawn() {
                Ok(mut c) => {
                    PID.store(c.id(), Ordering::SeqCst);
                    let _ = c.wait();
                    PID.store(0, Ordering::SeqCst);
                }
                Err(e) => println!("OETD mcp error {e}"),
            }
            thread::sleep(Duration::from_secs(1));
        }
        SUPERVISED.store(false, Ordering::SeqCst);
    });
}

fn kill() {
    let pid = PID.load(Ordering::SeqCst);
    if pid != 0 {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
}

/// The published state; `mcp get` adds whether the process runs (it starts after the publish).
fn json() -> String {
    format!("{{\"enabled\":{},\"port\":{PORT}}}", token().is_some())
}

pub fn boot(st: &State) {
    if token().is_some() {
        start();
    }
    st.set("mcp", &json());
}

/// `mcp get | token | off`. Socket only: neither the editor's CGI nor the MCP tools pass `mcp`.
/// `token` makes a new one, so the old one stops working; it is shown only in this reply.
pub fn request(sub: &str, arg: Option<&str>, st: &State) -> String {
    let r = match (sub, arg) {
        ("get", None) => return format!("{{\"ok\":true,\"value\":{},\"running\":{}}}", json(), PID.load(Ordering::SeqCst) != 0),
        ("token", None) => (|| {
            let mut b = [0u8; 16];
            fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| format!("/dev/urandom: {e}"))?;
            let t: String = b.iter().map(|x| format!("{x:02x}")).collect();
            data::with_rw(|d| data::save_in(d, CONF, format!("token={t}\n").as_bytes(), false, 0o600))?;
            start();
            Ok(t)
        })(),
        ("off", None) => data::with_rw(|d| match fs::remove_file(format!("{d}/{CONF}")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{CONF}: {e}")),
            _ => Ok(String::new()),
        })
        .map(|t| {
            ON.store(false, Ordering::SeqCst);
            kill();
            t
        }),
        _ => Err("usage: mcp get | token | off".into()),
    };
    match r {
        Ok(t) => {
            st.set("mcp", &json());
            if t.is_empty() { "{\"ok\":true}".into() } else { format!("{{\"ok\":true,\"token\":\"{t}\"}}") }
        }
        Err(e) => format!("{{\"ok\":false,\"error\":{}}}", esc(&e)),
    }
}

// ---- JSON: just enough for JSON-RPC requests and oetd's replies. ----

#[derive(Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(o) => o.iter().find(|e| e.0 == k).map(|e| &e.1),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
}

impl std::fmt::Display for J {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let list = |f: &mut std::fmt::Formatter, it: Vec<String>, o: &str, c: &str| write!(f, "{o}{}{c}", it.join(","));
        match self {
            J::Null => write!(f, "null"),
            J::Bool(b) => write!(f, "{b}"),
            J::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => write!(f, "{}", *n as i64),
            J::Num(n) => write!(f, "{n}"),
            J::Str(s) => write!(f, "{}", esc(s)),
            J::Arr(a) => list(f, a.iter().map(J::to_string).collect(), "[", "]"),
            J::Obj(o) => list(f, o.iter().map(|(k, v)| format!("{}:{v}", esc(k))).collect(), "{", "}"),
        }
    }
}

pub fn parse(s: &str) -> Option<J> {
    let mut p = P { b: s.as_bytes(), i: 0 };
    let v = p.value(0)?;
    p.ws();
    (p.i == p.b.len()).then_some(v)
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        let ok = self.b.get(self.i) == Some(&c);
        self.i += ok as usize;
        ok
    }
    fn lit(&mut self, w: &str, v: J) -> Option<J> {
        self.b[self.i..].starts_with(w.as_bytes()).then(|| {
            self.i += w.len();
            v
        })
    }
    fn value(&mut self, depth: u32) -> Option<J> {
        self.ws();
        if depth > 64 {
            return None;
        }
        Some(match *self.b.get(self.i)? {
            b'n' => self.lit("null", J::Null)?,
            b't' => self.lit("true", J::Bool(true))?,
            b'f' => self.lit("false", J::Bool(false))?,
            b'"' => J::Str(self.string()?),
            b'[' => {
                self.i += 1;
                let mut a = vec![];
                if !self.eat(b']') {
                    loop {
                        a.push(self.value(depth + 1)?);
                        if self.eat(b']') {
                            break;
                        }
                        self.eat(b',').then_some(())?;
                    }
                }
                J::Arr(a)
            }
            b'{' => {
                self.i += 1;
                let mut o = vec![];
                if !self.eat(b'}') {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.eat(b':').then_some(())?;
                        o.push((k, self.value(depth + 1)?));
                        if self.eat(b'}') {
                            break;
                        }
                        self.eat(b',').then_some(())?;
                    }
                }
                J::Obj(o)
            }
            _ => {
                let s = self.i;
                while self.b.get(self.i).is_some_and(|c| b"+-.eE0123456789".contains(c)) {
                    self.i += 1;
                }
                J::Num(std::str::from_utf8(&self.b[s..self.i]).ok()?.parse().ok()?)
            }
        })
    }
    fn string(&mut self) -> Option<String> {
        (self.b.get(self.i) == Some(&b'"')).then_some(())?;
        let s = self.i + 1;
        self.i = s;
        while *self.b.get(self.i)? != b'"' {
            self.i += if self.b[self.i] == b'\\' { 2 } else { 1 };
        }
        let raw = std::str::from_utf8(&self.b[s..self.i]).ok()?;
        self.i += 1;
        let mut o = String::new();
        let mut c = raw.chars();
        let hex = |c: &mut std::str::Chars| u32::from_str_radix(&c.by_ref().take(4).collect::<String>(), 16).ok();
        while let Some(ch) = c.next() {
            if ch != '\\' {
                o.push(ch);
                continue;
            }
            o.push(match c.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let mut u = hex(&mut c)?;
                    if (0xD800..0xDC00).contains(&u) {
                        (c.next()? == '\\' && c.next()? == 'u').then_some(())?;
                        u = 0x10000 + ((u - 0xD800) << 10) + hex(&mut c)?.checked_sub(0xDC00).filter(|l| *l < 0x400)?;
                    }
                    char::from_u32(u)?
                }
                e @ ('"' | '\\' | '/') => e,
                _ => return None,
            });
        }
        Some(o)
    }
}

// ---- PNG: fixed-Huffman deflate whose only matches are pixel repeats (distance 3, RGB). ----

struct Bits(Vec<u8>, u32, u32);

impl Bits {
    fn put(&mut self, v: u32, n: u32) {
        self.1 |= v << self.2;
        self.2 += n;
        while self.2 >= 8 {
            self.0.push(self.1 as u8);
            self.1 >>= 8;
            self.2 -= 8;
        }
    }
    /// Huffman codes are sent most significant bit first.
    fn code(&mut self, c: u32, n: u32) {
        self.put(c.reverse_bits() >> (32 - n), n)
    }
    fn sym(&mut self, s: u32) {
        match s {
            0..=143 => self.code(0x30 + s, 8),
            144..=255 => self.code(0x190 + s - 144, 9),
            256..=279 => self.code(s - 256, 7),
            _ => self.code(0xC0 + s - 280, 8),
        }
    }
}

fn deflate(d: &[u8]) -> Vec<u8> {
    const BASE: [usize; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
    const EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    let mut b = Bits(vec![], 0, 0);
    b.put(0b011, 3); // the last block, fixed Huffman
    let mut i = 0;
    while i < d.len() {
        let n = if i >= 3 { d[i..].iter().zip(&d[i - 3..]).take(258).take_while(|(x, y)| x == y).count() } else { 0 };
        if n >= 3 {
            let c = BASE.iter().rposition(|&x| x <= n).unwrap();
            b.sym(257 + c as u32);
            b.put((n - BASE[c]) as u32, EXTRA[c]);
            b.code(2, 5); // distance 3
            i += n;
        } else {
            b.sym(d[i] as u32);
            i += 1;
        }
    }
    b.sym(256);
    b.put(0, 7);
    b.0
}

pub fn crc32(b: &[u8]) -> u32 {
    !b.iter().fold(!0u32, |c, &x| (0..8).fold(c ^ x as u32, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }))
}

pub fn png(w: usize, rgb: &[u8]) -> Vec<u8> {
    let raw: Vec<u8> = rgb.chunks(w * 3).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect();
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &x| ((a + x as u32) % 65521, (b + (a + x as u32) % 65521) % 65521));
    let mut z = vec![0x78, 0x01];
    z.extend(deflate(&raw));
    z.extend(((b << 16) | a).to_be_bytes());
    let mut ihdr = (w as u32).to_be_bytes().to_vec();
    ihdr.extend(((rgb.len() / w / 3) as u32).to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    for (t, d) in [(b"IHDR", ihdr), (b"IDAT", z), (b"IEND", vec![])] {
        o.extend((d.len() as u32).to_be_bytes());
        let c: Vec<u8> = t.iter().chain(&d).copied().collect();
        o.extend(&c);
        o.extend(crc32(&c).to_be_bytes());
    }
    o
}

// ---- The server: `oetd mcp`. ----

/// (tool, socket request, description). In the request, `{p}` is a required parameter, `{p?}` an
/// optional one (dropped with its space when absent) and `{p!}` one sent escaped as `ui` text.
const TOOLS: &[(&str, &str, &str)] = &[
    ("device_describe", "describe", "List the device's peripherals: id, name, kind."),
    ("device_get", "get {id}", "The current state of one peripheral (id from device_describe), as JSON."),
    ("device_set", "set {id} {value}", "Change a peripheral setting, e.g. id=backlight value=50, id=lights value=on. The reply says what is accepted."),
    ("ui_get", "ui get", "The layout on screen: its source (a file, `preview`, `app:<name>`) and its text."),
    ("ui_check", "ui check {text!}", "Check an `oetd-ui 1` layout text (resource oet://spec/ui) without showing it. An error names the line."),
    ("ui_render", "", "Render a layout as a PNG, pixel for pixel as the device draws it (the camera band is black). Without text: the layout on screen, on its current page."),
    ("ui_preview", "ui preview {text!}", "Show a layout on the device screen now, without saving it."),
    ("ui_save", "ui save", "Save the layout on screen as the device's layout (the previous one is kept as ui.conf.prev)."),
    ("ui_reset", "ui reset", "Put the saved layout back on screen."),
    ("ui_page", "ui page {name?}", "Without name: the current page and the layout's pages. With name: show that page."),
    ("ui_var", "ui var {name} {text!}", "Set a layout variable, shown wherever the layout writes {name}."),
    ("ui_vars", "ui vars", "Every layout variable."),
    ("ui_images", "ui images", "The images stored for layouts."),
    ("ui_image_upload", "ui image {name} {base64}", "Store an image for layouts. base64 of the .img format: u32 LE width, u32 LE height, then width*height ARGB1555 pixels (u16 LE)."),
    ("app_list", "app list", "Installed apps (resource oet://spec/apps)."),
    ("app_install", "app install {path}", "Install an app from a directory or .tar already on the device."),
    ("app_start", "app start {name}", "Start an app: it owns the screen until it stops."),
    ("app_stop", "app stop", "Stop the running app; the platform screen comes back."),
    ("app_remove", "app remove {name}", "Delete an installed app."),
    ("app_logs", "app logs {name}", "The last 200 lines an app printed."),
    ("app_msg", "app msg {name} {to} {text!}", "Send a message to an app (to=app) or to its web app (to=web)."),
    ("app_msgs", "app msgs {name} {to} {after}", "Messages sent to an app (to=app) or its web app (to=web) after sequence number `after` (0 for all)."),
    ("ssh_get", "ssh get", "Whether the SSH server is enabled and running."),
    ("ssh_keys", "ssh keys", "The public keys allowed to log in as root."),
    ("ssh_key", "ssh key {key}", "Allow one more OpenSSH public key (one line)."),
    ("ssh_on", "ssh on", "Enable the SSH server (needs a key)."),
    ("ssh_off", "ssh off", "Disable the SSH server."),
];

const SPEC_UI: &str = include_str!("../../docs/spec/oetd-ui.md");
const SPEC_APPS: &str = include_str!("../../docs/spec/oetd-apps.md");

fn ask(line: &str) -> Result<String, String> {
    let e = |e: std::io::Error| format!("{}: {e}", crate::sock());
    let s = UnixStream::connect(crate::sock()).map_err(e)?;
    writeln!(&s, "{line}").map_err(e)?;
    let mut r = String::new();
    BufReader::new(s).read_line(&mut r).map_err(e)?;
    Ok(r.trim().to_string())
}

/// The template's parameters: (name, required, escaped).
fn params(t: &str) -> Vec<(&str, bool, bool)> {
    t.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(p, _)| {
        let n = p.trim_end_matches(['?', '!']);
        (n, !p.ends_with('?'), p.ends_with('!'))
    }).collect()
}

/// The socket request of a tool call. A raw value never carries a line break, and only the last
/// one may hold spaces; escaped ones are made one line by esc().
fn request_line(t: &str, args: Option<&J>) -> Result<String, String> {
    let ps = params(t);
    let mut out = vec![t.split('{').next().unwrap_or("").trim_end().to_string()];
    for (i, (n, req, escaped)) in ps.iter().enumerate() {
        let v = match args.and_then(|a| a.get(n)) {
            Some(J::Str(s)) => s.clone(),
            Some(v @ (J::Num(_) | J::Bool(_))) => v.to_string(),
            None | Some(J::Null) if !req => continue,
            _ => return Err(format!("{n}: a string is required")),
        };
        if *escaped {
            let e = esc(&v);
            out.push(e[1..e.len() - 1].to_string());
        } else if v.is_empty() || v.contains(['\n', '\r']) || (i + 1 < ps.len() && v.contains(char::is_whitespace)) {
            return Err(format!("{n}: {v:?} is not allowed here"));
        } else {
            out.push(v);
        }
    }
    Ok(out.join(" "))
}

fn render(args: Option<&J>) -> Result<String, String> {
    let arg = |k| args.and_then(|a| a.get(k)).and_then(J::str).map(String::from);
    let (text, page) = match arg("text") {
        Some(t) => (t, arg("page")),
        None => {
            let g = parse(&ask("ui get")?).and_then(|g| g.get("text")?.str().map(String::from)).ok_or("ui get: no text")?;
            // A layout without pages has page "".
            let cur = || parse(&ask("ui page").ok()?)?.get("page")?.str().filter(|p| !p.is_empty()).map(String::from);
            (g, arg("page").or_else(cur))
        }
    };
    if page.as_deref().is_some_and(|p| p.is_empty() || p.contains(char::is_whitespace)) {
        return Err("page: not a page name".into());
    }
    let e = esc(&text);
    let rep = ask(&format!("ui render {}{}", page.map_or(String::new(), |p| format!("page={p} ")), &e[1..e.len() - 1]))?;
    let rle = parse(&rep).and_then(|j| unbase64(j.get("rle")?.str()?)).ok_or(rep)?;
    let mut rgb = Vec::with_capacity(crate::ui::W * crate::ui::H * 3);
    for r in rle.chunks_exact(4) {
        let p = u16::from_le_bytes([r[2], r[3]]);
        let c = |s: u16| ((p >> s & 31) << 3 | (p >> s & 31) >> 2) as u8;
        for _ in 0..u16::from_le_bytes([r[0], r[1]]) {
            rgb.extend([c(10), c(5), c(0)]);
        }
    }
    if rgb.len() != crate::ui::W * crate::ui::H * 3 {
        return Err(format!("ui render: {} pixels", rgb.len() / 3));
    }
    Ok(base64(&png(crate::ui::W, &rgb)))
}

fn tools_list() -> String {
    let tools: Vec<String> = TOOLS.iter().map(|(name, t, desc)| {
        let ps = if *name == "ui_render" { vec![("text", false, true), ("page", false, false)] } else { params(t) };
        let props: Vec<String> = ps.iter().map(|(n, ..)| format!("{}:{{\"type\":\"string\"}}", esc(n))).collect();
        let req: Vec<String> = ps.iter().filter(|p| p.1).map(|p| esc(p.0)).collect();
        format!("{{\"name\":{},\"description\":{},\"inputSchema\":{{\"type\":\"object\",\"properties\":{{{}}},\"required\":[{}]}}}}",
            esc(name), esc(desc), props.join(","), req.join(","))
    }).collect();
    format!("{{\"tools\":[{}]}}", tools.join(","))
}

fn tools_call(p: Option<&J>) -> Result<String, (i32, String)> {
    let name = p.and_then(|p| p.get("name")?.str()).unwrap_or("");
    let Some((_, t, _)) = TOOLS.iter().find(|x| x.0 == name) else { return Err((-32602, format!("unknown tool {name}"))) };
    let args = p.and_then(|p| p.get("arguments"));
    let content = |r: Result<String, String>, image: bool| match r {
        Ok(png) if image => format!("{{\"content\":[{{\"type\":\"image\",\"mimeType\":\"image/png\",\"data\":\"{png}\"}}],\"isError\":false}}"),
        Ok(r) => format!("{{\"content\":[{{\"type\":\"text\",\"text\":{}}}],\"isError\":{}}}", esc(&r), r.starts_with("{\"ok\":false")),
        Err(e) => format!("{{\"content\":[{{\"type\":\"text\",\"text\":{}}}],\"isError\":true}}", esc(&e)),
    };
    Ok(if name == "ui_render" { content(render(args), true) } else { content(request_line(t, args).and_then(|l| ask(&l)), false) })
}

fn ids() -> Vec<String> {
    let d = ask("describe").ok().and_then(|r| parse(&r));
    match d.as_ref().and_then(|d| d.get("peripherals")) {
        Some(J::Arr(a)) => a.iter().filter_map(|p| p.get("id")?.str().map(String::from)).collect(),
        _ => vec![],
    }
}

fn resources_list() -> String {
    let mut r = vec![
        "{\"uri\":\"oet://spec/ui\",\"name\":\"Screen layouts (oetd-ui 1) and the web editor\",\"mimeType\":\"text/markdown\"}".to_string(),
        "{\"uri\":\"oet://spec/apps\",\"name\":\"Apps: install, run, screen, web app, messages\",\"mimeType\":\"text/markdown\"}".to_string(),
    ];
    r.extend(ids().iter().map(|id| format!("{{\"uri\":\"oet://state/{id}\",\"name\":\"State of {id}\",\"mimeType\":\"application/json\"}}")));
    format!("{{\"resources\":[{}]}}", r.join(","))
}

fn resources_read(p: Option<&J>) -> Result<String, (i32, String)> {
    let uri = p.and_then(|p| p.get("uri")?.str()).unwrap_or("");
    let (mime, text) = match uri {
        "oet://spec/ui" => ("text/markdown", SPEC_UI.to_string()),
        "oet://spec/apps" => ("text/markdown", SPEC_APPS.to_string()),
        u => match u.strip_prefix("oet://state/").filter(|id| ids().iter().any(|i| i == id)) {
            Some(id) => ("application/json", ask(&format!("get {id}")).map_err(|e| (-32603, e))?),
            None => return Err((-32002, format!("resource {u} not found"))),
        },
    };
    Ok(format!("{{\"contents\":[{{\"uri\":{},\"mimeType\":\"{mime}\",\"text\":{}}}]}}", esc(uri), esc(&text)))
}

const INSTRUCTIONS: &str = "An OET-213H device: a 7-inch 600x1024 portrait touch screen with a camera band, \
speaker, mic, RFID reader, lights. Every tool is one request to oetd, the device's platform daemon. \
Read oet://spec/ui before writing a layout, and check it with ui_check / ui_render before ui_preview.";

/// One JSON-RPC message; None for a notification or a response (HTTP 202).
pub fn rpc(m: &J) -> Option<String> {
    let id = m.get("id")?;
    m.get("method")?;
    let p = m.get("params");
    let r = match m.get("method").and_then(J::str).unwrap_or("") {
        "initialize" => {
            // The client's version when it is one this server speaks, else the latest.
            let v = p.and_then(|p| p.get("protocolVersion")?.str()).filter(|v| ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"].contains(v));
            Ok(format!(
                "{{\"protocolVersion\":\"{}\",\"capabilities\":{{\"tools\":{{}},\"resources\":{{}}}},\"serverInfo\":{{\"name\":\"oetd\",\"version\":\"{}\"}},\"instructions\":{}}}",
                v.unwrap_or("2025-11-25"), env!("CARGO_PKG_VERSION"), esc(INSTRUCTIONS)
            ))
        }
        "ping" => Ok("{}".into()),
        "tools/list" => Ok(tools_list()),
        "tools/call" => tools_call(p),
        "resources/list" => Ok(resources_list()),
        "resources/read" => resources_read(p),
        m => Err((-32601, format!("method {m} not found"))),
    };
    Some(match r {
        Ok(r) => format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{r}}}"),
        Err((c, e)) => format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{c},\"message\":{}}}}}", esc(&e)),
    })
}

/// Comparison time independent of where the strings differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// One HTTP exchange, then the connection closes. LAN peers only, like the editor.
pub fn handle(s: TcpStream, token: &str) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let reply = |code: &str, extra: &str, body: &str| {
        let ct = if body.is_empty() { "" } else { "Content-Type: application/json\r\n" };
        write!(&s, "HTTP/1.1 {code}\r\n{ct}{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    };
    if !matches!(s.peer_addr()?.ip(), IpAddr::V4(ip) if ip.is_private() || ip.is_loopback()) {
        return reply("403 Forbidden", "", "");
    }
    let mut r = BufReader::new(&s);
    let mut line = String::new();
    r.by_ref().take(8192).read_line(&mut line)?;
    let mut w = line.split_whitespace();
    let (method, path) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or("").to_string());
    let (mut len, mut auth) = (0, false);
    for _ in 0..100 {
        line.clear();
        r.by_ref().take(8192).read_line(&mut line)?;
        let Some((k, v)) = line.trim_end().split_once(':') else { break };
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => len = v.trim().parse().unwrap_or(usize::MAX),
            "authorization" => auth = same(v.trim().as_bytes(), format!("Bearer {token}").as_bytes()),
            _ => {}
        }
    }
    if len > 4 << 20 {
        return reply("413 Content Too Large", "", "");
    }
    // Read before any reply: closing with unread bytes resets the connection, losing the reply.
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    if path.split('?').next() != Some("/mcp") {
        return reply("404 Not Found", "", "");
    }
    if !auth {
        return reply("401 Unauthorized", "WWW-Authenticate: Bearer\r\n", "");
    }
    if method != "POST" {
        return reply("405 Method Not Allowed", "Allow: POST\r\n", ""); // no server-initiated SSE stream
    }
    match std::str::from_utf8(&body).ok().and_then(parse) {
        None => reply("400 Bad Request", "", "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32700,\"message\":\"parse error\"}}"),
        Some(m) => match rpc(&m) {
            Some(out) => reply("200 OK", "", &out),
            None => reply("202 Accepted", "", ""),
        },
    }
}

/// `oetd mcp`, run by oetd: serves until killed.
pub fn serve() -> Result<(), String> {
    let token = token().ok_or(format!("no token in {}/{CONF}", data::DIR))?;
    let l = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| format!(":{PORT}: {e}"))?;
    println!("OETD mcp listening on :{PORT}");
    for s in l.incoming().flatten() {
        let t = token.clone();
        thread::spawn(move || handle(s, &t));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip() {
        let t = r#"{"a":[1,-2.5,true,null,"x\"\n\u00e9\ud83d\ude00"],"b":{}}"#;
        let j = parse(t).unwrap();
        assert_eq!(j.get("a").map(J::to_string).unwrap(), "[1,-2.5,true,null,\"x\\\"\\né😀\"]");
        for bad in ["", "{", "[1,]", "{\"a\" 1}", "\"\\x\"", "1 2", &"[".repeat(100)] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn requests_from_templates() {
        let a = parse(r#"{"id":"rtc","value":"on now","text":"oetd-ui 1\nlabel text=\"a\"","name":"x y","after":5}"#).unwrap();
        assert_eq!(request_line("set {id} {value}", Some(&a)).unwrap(), "set rtc on now");
        assert_eq!(request_line("ui check {text!}", Some(&a)).unwrap(), r#"ui check oetd-ui 1\nlabel text=\"a\""#);
        assert_eq!(request_line("ui page {name?}", None).unwrap(), "ui page");
        assert_eq!(request_line("app msgs {id} {to?} {after}", Some(&a)).unwrap(), "app msgs rtc 5");
        assert!(request_line("app msg {name} {to} {text!}", Some(&a)).unwrap_err().contains("not allowed"), "a space shifts the words");
        assert!(request_line("get {id}", None).unwrap_err().contains("required"));
        let nl = parse(r#"{"id":"rtc\nmcp off"}"#).unwrap();
        assert!(request_line("get {id}", Some(&nl)).is_err(), "no second request through a line break");
        assert_eq!(params("app msg {name} {to} {text!}"), [("name", true, false), ("to", true, false), ("text", true, true)]);
    }

    #[test]
    fn png_inflates() {
        // A flat band, a gradient row, then flat again: runs and literals.
        let (w, h) = (40, 6);
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| if i / w == 2 { [i as u8, 7, 200] } else { [10, 20, 30] }).collect();
        let p = png(w, &rgb);
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        let n = u32::from_be_bytes(p[33..37].try_into().unwrap()) as usize;
        assert_eq!(&p[37..41], b"IDAT");
        assert_eq!(u32::from_be_bytes(p[41 + n..45 + n].try_into().unwrap()), crc32(&p[37..41 + n]));
        let mut py = Command::new("python3")
            .args(["-c", "import sys,zlib; sys.stdout.buffer.write(zlib.decompress(sys.stdin.buffer.read()))"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        py.stdin.take().unwrap().write_all(&p[41..41 + n]).unwrap();
        let raw = py.wait_with_output().unwrap().stdout;
        let want: Vec<u8> = rgb.chunks(w * 3).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect();
        assert_eq!(raw, want);
        assert!(n < want.len() / 4, "compressed: {n} of {}", want.len());
    }

    #[test]
    fn rpc_and_http() {
        let init = rpc(&parse(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).unwrap()).unwrap();
        assert!(init.starts_with(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18""#), "{init}");
        assert_eq!(rpc(&parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap()), None);
        let list = parse(&rpc(&parse(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#).unwrap()).unwrap()).unwrap();
        let Some(J::Arr(tools)) = list.get("result").and_then(|r| r.get("tools")) else { panic!() };
        assert_eq!(tools.len(), TOOLS.len());
        assert!(!TOOLS.iter().any(|t| t.1.starts_with("mcp") || t.1.starts_with("editor") || t.1.starts_with("service") || t.1.starts_with("ota")));
        let call = rpc(&parse(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"device_get","arguments":{"id":"rtc"}}}"#).unwrap()).unwrap();
        assert!(call.contains("\"isError\":true"), "no oetd socket on the host: {call}");
        assert!(rpc(&parse(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#).unwrap()).unwrap().contains("-32601"));
        assert!(rpc(&parse(r#"{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"oet://spec/ui"}}"#).unwrap()).unwrap().contains("oetd-ui 1"));

        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        thread::spawn(move || {
            for s in l.incoming().flatten() {
                let _ = handle(s, "0123456789abcdef0123456789abcdef");
            }
        });
        let http = |auth: &str, body: &str| {
            let mut c = TcpStream::connect(addr).unwrap();
            write!(c, "POST /mcp HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut o = String::new();
            c.read_to_string(&mut o).unwrap();
            o
        };
        let ping = r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#;
        assert!(http("", ping).starts_with("HTTP/1.1 401"));
        assert!(http("Authorization: Bearer 0123456789abcdef0123456789abcdeX\r\n", ping).starts_with("HTTP/1.1 401"));
        let ok = http("Authorization: Bearer 0123456789abcdef0123456789abcdef\r\n", ping);
        assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with(r#"{"jsonrpc":"2.0","id":7,"result":{}}"#), "{ok}");
        assert!(http("Authorization: Bearer 0123456789abcdef0123456789abcdef\r\n", "{").starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn control_without_oet_data() {
        let st = State::default();
        assert_eq!(request("get", None, &st), "{\"ok\":true,\"value\":{\"enabled\":false,\"port\":8080},\"running\":false}");
        assert!(request("token", None, &st).contains("\"ok\":false"), "no oet-data on the host");
        assert!(request("bogus", None, &st).contains("usage: mcp"));
    }
}
