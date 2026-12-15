// Apps (docs/spec/oetd-apps.md): oet-data/oetd/apps/<name>/ holds app.conf, the program, an optional
// ui.conf (its screen) and www/ (its web app). One app runs at a time: it owns the screen, talks to
// oetd over /run/oetd.sock, and exchanges `app msg` with its web app.
use crate::{
    api::{esc, unesc},
    data,
    layout::{self, name_ok, Source},
    state::State,
};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Read},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

const ACTIVE_FILE: &str = "app.active";
const PREINSTALL_DIR: &str = "/usr/share/oetd/preinstall";
const PREINSTALLED_DIR: &str = ".preinstalled";
const STAGE: &str = "/tmp/oetd-app-install";
const MAX_FILES: usize = 512;
const LOG_LINES: usize = 200;
const MSGS: usize = 200;
const MAX_MSG: usize = 64 << 10;

/// The running app, and the pid of its process group (0 = none, or between restarts).
static ACTIVE: Mutex<Option<String>> = Mutex::new(None);
static PID: AtomicU32 = AtomicU32::new(0);
/// Moves on at every start and stop: a supervisor thread of an older generation ends.
static GEN: AtomicU64 = AtomicU64::new(0);
static LOGS: Mutex<BTreeMap<String, VecDeque<String>>> = Mutex::new(BTreeMap::new());
/// (seq, app, to, text) of the last messages, for web apps that poll (`app msgs`).
static INBOX: Mutex<VecDeque<(u64, String, String, String)>> = Mutex::new(VecDeque::new());
static SEQ: AtomicU64 = AtomicU64::new(0);
static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

fn dir(name: &str) -> String {
    format!("{}/apps/{name}", data::DIR)
}

#[derive(Debug, PartialEq)]
pub struct Conf {
    pub name: String,
    pub version: String,
    /// The program, relative to the app directory.
    pub exec: String,
    /// oetd ids the app uses, checked against `describe` at install.
    pub needs: Vec<String>,
    /// Optional loopback HTTP port exposed by the app for same-origin `/apps/<name>/local/` proxying.
    pub local_port: Option<u16>,
}

/// A path inside the app: relative, no `..`, no empty or hidden component.
fn rel_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= 200 && p.split('/').all(|c| !c.is_empty() && !c.starts_with('.') && c.chars().all(|ch| !ch.is_control()))
}

/// `app.conf`: `key=value` lines, `#` comments.
pub fn parse_conf(text: &str) -> Result<Conf, String> {
    let mut kv = BTreeMap::new();
    for (n, l) in text.lines().enumerate().map(|(n, l)| (n + 1, l.trim())) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let (k, v) = l.split_once('=').ok_or(format!("app.conf line {n}: expected key=value"))?;
        if !["name", "version", "exec", "needs", "local_port"].contains(&k.trim()) {
            return Err(format!("app.conf line {n}: unknown key {}", k.trim()));
        }
        kv.insert(k.trim().to_string(), v.trim().to_string());
    }
    let name = kv.remove("name").ok_or("app.conf: missing name")?;
    if !name_ok(&name) {
        return Err(format!("app.conf: name {name}: expected [a-z0-9_-]{{1,32}}"));
    }
    let exec = kv.remove("exec").ok_or("app.conf: missing exec")?;
    if !rel_ok(&exec) {
        return Err(format!("app.conf: exec {exec}: expected a path inside the app"));
    }
    let ids = layout::ids();
    let needs: Vec<String> = kv.remove("needs").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if let Some(id) = needs.iter().find(|id| !ids.contains(&id.as_str())) {
        return Err(format!("app.conf: needs {id}, which `describe` does not list"));
    }
    let local_port = match kv.remove("local_port") {
        Some(p) => match p.parse::<u16>() {
            Ok(port) if port >= 1024 => Some(port),
            _ => return Err(format!("app.conf: local_port {p}: expected 1024-65535")),
        },
        None => None,
    };
    Ok(Conf { name, version: kv.remove("version").unwrap_or_else(|| "0".into()), exec, needs, local_port })
}

/// The optional `local_port` declared in an installed app's `app.conf`.
pub fn local_port(name: &str) -> Option<u16> {
    local_port_in(data::DIR, name)
}

pub fn local_port_in(data_dir: &str, name: &str) -> Option<u16> {
    if !name_ok(name) {
        return None;
    }
    let text = fs::read_to_string(format!("{data_dir}/apps/{name}/app.conf")).ok()?;
    parse_conf(&text).ok()?.local_port
}

/// Every regular file under `root`, as (relative path, executable); symlinks are refused.
fn files(root: &Path) -> Result<Vec<(String, bool)>, String> {
    let mut out = vec![];
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?.flatten() {
            let (p, m) = (e.path(), fs::symlink_metadata(e.path()).map_err(|e| e.to_string())?);
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().to_string();
            if !rel_ok(&rel) {
                return Err(format!("{rel}: not an allowed file name"));
            }
            if m.file_type().is_symlink() {
                return Err(format!("{rel}: symlinks are not allowed"));
            } else if m.is_dir() {
                todo.push(p);
            } else {
                out.push((rel, m.permissions().mode() & 0o111 != 0));
            }
            if out.len() > MAX_FILES {
                return Err(format!("more than {MAX_FILES} files"));
            }
        }
    }
    Ok(out)
}

/// Checks a staged app: app.conf, its program, its ui.conf, its file names. Returns the conf and files.
pub fn check(root: &Path) -> Result<(Conf, Vec<(String, bool)>), String> {
    let conf = parse_conf(&fs::read_to_string(root.join("app.conf")).map_err(|e| format!("app.conf: {e}"))?)?;
    let list = files(root)?;
    match list.iter().find(|(p, _)| *p == conf.exec) {
        None => return Err(format!("exec {}: no such file in the app", conf.exec)),
        Some((_, false)) => return Err(format!("exec {}: not executable", conf.exec)),
        _ => {}
    }
    if let Ok(ui) = fs::read_to_string(root.join("ui.conf")) {
        layout::parse_in(&root.to_string_lossy(), &ui).map_err(|e| format!("ui.conf {e}"))?;
    }
    Ok((conf, list))
}

fn stage_in(path: &str, stage_dir: &Path) -> Result<PathBuf, String> {
    let _ = fs::remove_dir_all(stage_dir);
    fs::create_dir_all(stage_dir).map_err(|e| format!("{}: {e}", stage_dir.display()))?;
    let src = Path::new(path);
    let stage_str = stage_dir.to_str().ok_or("invalid stage path")?;
    let ok = if src.is_dir() {
        Command::new("cp").args(["-a", "--", &format!("{path}/."), stage_str]).status()
    } else {
        Command::new("tar").args(["-xf", path, "-C", stage_str]).status()
    };
    if !ok.is_ok_and(|s| s.success()) {
        return Err(format!("{path}: cannot unpack (a directory or a .tar)"));
    }
    // A tar usually holds one top directory.
    let entries: Vec<PathBuf> = fs::read_dir(stage_dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    match entries.as_slice() {
        [one] if one.is_dir() && !stage_dir.join("app.conf").exists() => Ok(one.clone()),
        _ => Ok(stage_dir.to_path_buf()),
    }
}

fn stage(path: &str) -> Result<PathBuf, String> {
    stage_in(path, Path::new(STAGE))
}

/// The version an install replaced: `app rollback` swaps it back (#14). Not an app: its name starts with a dot.
fn prev(d: &str, name: &str) -> String {
    format!("{d}/apps/.prev/{name}")
}

fn write_app_in(d: &str, root: &Path, name: &str, list: &[(String, bool)]) -> Result<(), String> {
    let (cur, old) = (format!("{d}/apps/{name}"), prev(d, name));
    let _ = fs::remove_dir_all(&old);
    if Path::new(&cur).exists() {
        fs::create_dir_all(format!("{d}/apps/.prev")).and_then(|_| fs::rename(&cur, &old)).map_err(|e| format!("{cur}: {e}"))?;
    }
    let w = list.iter().try_for_each(|(rel, exe)| {
        let bytes = fs::read(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        data::save_in(d, &format!("apps/{name}/{rel}"), &bytes, false, if *exe { 0o755 } else { 0o644 })
    });
    if w.is_err() && Path::new(&old).exists() {
        let _ = fs::remove_dir_all(&cur);
        let _ = fs::rename(&old, &cur);
    }
    w
}

/// Installs a checked app over the old version, which goes to `.prev`; its data stays. The app is restarted
/// if it was the one running, and a failed write puts the old version back.
pub fn install(path: &str, st: &Arc<State>) -> Result<(), String> {
    let root = stage(path)?;
    let r = check(&root).and_then(|(conf, list)| {
        let name = conf.name;
        let was = ACTIVE.lock().unwrap().as_deref() == Some(name.as_str());
        if was {
            stop(st, false);
        }
        let r = data::with_rw(|d| write_app_in(d, &root, &name, &list));
        if was {
            start(&name, st, false)?;
        }
        r
    });
    let _ = fs::remove_dir_all(STAGE);
    link_web();
    r
}

/// Swaps an app with the version its last install replaced (so a second rollback undoes the first).
fn rollback(name: &str, st: &Arc<State>) -> Result<(), String> {
    let was = ACTIVE.lock().unwrap().as_deref() == Some(name);
    let r = data::with_rw(|d| {
        let (cur, old, tmp) = (format!("{d}/apps/{name}"), prev(d, name), format!("{d}/apps/.prev/.swap"));
        if !Path::new(&old).is_dir() {
            return Err(format!("{name}: no previous version"));
        }
        if was {
            stop(st, false);
        }
        let _ = fs::remove_dir_all(&tmp);
        fs::rename(&cur, &tmp).and_then(|_| fs::rename(&old, &cur)).and_then(|_| fs::rename(&tmp, &old)).map_err(|e| format!("{name}: {e}"))
    });
    if was {
        start(name, st, false)?;
    }
    link_web();
    r
}

/// Stops the app for an OS update, leaving it the one that starts at the next boot.
pub fn pause(st: &State) {
    stop(st, false);
}

/// /run/oetd/www/apps/<name> -> the app's www/, so the editor's httpd serves /apps/<name>/.
pub fn link_web() {
    let web = "/run/oetd/www/apps";
    let _ = fs::remove_dir_all(web);
    if fs::create_dir_all(web).is_err() {
        return;
    }
    for e in fs::read_dir(format!("{}/apps", data::DIR)).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let www = format!("{}/www", dir(&n));
        if name_ok(&n) && Path::new(&www).is_dir() {
            let _ = std::os::unix::fs::symlink(&www, format!("{web}/{n}"));
        }
    }
}

fn log(name: &str, line: String) {
    println!("OETD app {name}: {line}");
    let mut l = LOGS.lock().unwrap();
    let q = l.entry(name.into()).or_default();
    if q.len() == LOG_LINES {
        q.pop_front();
    }
    q.push_back(line);
}

fn state(st: &State) {
    let a = ACTIVE.lock().unwrap().clone();
    let pid = PID.load(Ordering::SeqCst);
    st.set("app", &format!("{{\"active\":{},\"pid\":{}}}", a.as_deref().map_or("null".into(), esc), if pid == 0 { "null".into() } else { pid.to_string() }));
}

/// Back to the layout loaded at boot.
fn platform_screen() {
    let s = layout::source(true);
    if let Ok(l) = layout::parse_in(data::DIR, &s.text) {
        layout::show(l, s, false);
    }
}

fn start(name: &str, st: &Arc<State>, persist: bool) -> Result<(), String> {
    let d = dir(name);
    let conf = parse_conf(&fs::read_to_string(format!("{d}/app.conf")).map_err(|_| format!("app {name} is not installed"))?)?;
    let ui = fs::read_to_string(format!("{d}/ui.conf")).ok().map(|t| layout::parse_in(&d, &t).map(|l| (l, t))).transpose().map_err(|e| format!("ui.conf {e}"))?;
    if persist {
        data::with_rw(|dd| data::save_in(dd, ACTIVE_FILE, format!("{name}\n").as_bytes(), false, 0o644))?;
    }
    stop(st, false);
    if let Some((l, text)) = ui {
        layout::show(l, Source { path: format!("app:{name}"), text }, false);
    }
    *ACTIVE.lock().unwrap() = Some(name.into());
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let (name, st) = (name.to_string(), st.clone());
    thread::spawn(move || loop {
        if GEN.load(Ordering::SeqCst) != gen {
            break; // stopped, or another app started
        }
        let spawned = Command::new(format!("{d}/{}", conf.exec))
            .current_dir(&d)
            .env("OETD_SOCK", "/run/oetd.sock")
            .env("OETD_APP", &name)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0) // `app stop` signals the whole group: the app and its pipelines
            .spawn();
        let mut c = match spawned {
            Ok(c) => c,
            Err(e) => {
                log(&name, format!("cannot start {}: {e}", conf.exec));
                if GEN.load(Ordering::SeqCst) == gen {
                    *ACTIVE.lock().unwrap() = None;
                    platform_screen();
                    state(&st);
                }
                break;
            }
        };
        PID.store(c.id(), Ordering::SeqCst);
        state(&st);
        for out in [c.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), c.stderr.take().map(|o| Box::new(o) as _)].into_iter().flatten() {
            let n = name.clone();
            thread::spawn(move || {
                // A line is cut at 4 KiB: an app that writes binary cannot grow oetd.
                let (mut r, mut buf) = (BufReader::new(out), vec![]);
                while r.by_ref().take(4096).read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                    log(&n, String::from_utf8_lossy(&buf).trim_end().to_string());
                    buf.clear();
                }
            });
        }
        let rc = c.wait().map_or(-1, |s| s.code().unwrap_or(-1));
        // The program is gone, but children it left (a subscriber pipeline) would still act on
        // events: end the whole group before anything restarts.
        crate::ffi::kill(-(c.id() as i32), 15);
        let _ = PID.compare_exchange(c.id(), 0, Ordering::SeqCst, Ordering::SeqCst);
        if GEN.load(Ordering::SeqCst) != gen {
            break;
        }
        log(&name, format!("exited rc={rc}"));
        if rc == 0 {
            // The app finished: the platform takes the screen back.
            *ACTIVE.lock().unwrap() = None;
            platform_screen();
            break;
        }
        thread::sleep(Duration::from_secs(2));
    });
    Ok(())
}

/// Stops the running app (its whole process group) and gives the screen back.
fn stop(st: &State, persist: bool) {
    GEN.fetch_add(1, Ordering::SeqCst);
    let was = ACTIVE.lock().unwrap().take();
    shutdown();
    if was.is_some() {
        platform_screen();
    }
    if persist {
        let _ = data::remove(ACTIVE_FILE);
    }
    state(st);
}

/// SIGTERM to the app's process group, when oetd stops.
pub fn shutdown() {
    crate::ffi::kill(-(PID.load(Ordering::SeqCst) as i32), 15);
}

fn preinstall_tars(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut tars = vec![];
    for e in rd.flatten() {
        let p = e.path();
        if let Some(name) = e.file_name().to_str() {
            if name.ends_with(".tar") && p.is_file() {
                tars.push((name.to_string(), p));
            }
        }
    }
    tars.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(tars)
}

/// Seeds any unapplied `*.tar` bundles from `preinstall_dir` into `data_dir`.
/// Each applied archive writes `<data_dir>/.preinstalled/<filename>` so it is never re-applied;
/// if `<data_dir>/app.active` does not exist yet, the first seeded app becomes active.
pub fn seed_from(preinstall_dir: &Path, data_dir: &str) {
    let tars = match preinstall_tars(preinstall_dir) {
        Ok(t) => t,
        Err(e) => {
            println!("OETD preinstall {e}");
            return;
        }
    };
    for (filename, path) in tars {
        let sentinel = format!("{PREINSTALLED_DIR}/{filename}");
        if Path::new(data_dir).join(&sentinel).exists() {
            continue;
        }
        let stage_dir = std::env::temp_dir().join(format!(
            "oetd-preinstall-{}-{}",
            std::process::id(),
            STAGE_SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let res = stage_in(&path.to_string_lossy(), &stage_dir).and_then(|root| {
            let (conf, list) = check(&root)?;
            write_app_in(data_dir, &root, &conf.name, &list)?;
            Ok(conf.name)
        });
        let _ = fs::remove_dir_all(&stage_dir);
        let name = match res {
            Ok(name) => name,
            Err(e) => {
                println!("OETD preinstall {filename}: {e}");
                continue;
            }
        };
        if let Err(e) = data::save_in(data_dir, &sentinel, format!("{name}\n").as_bytes(), false, 0o644) {
            println!("OETD preinstall {filename} sentinel: {e}");
            continue;
        }
        if !Path::new(data_dir).join(ACTIVE_FILE).exists() {
            if let Err(e) = data::save_in(data_dir, ACTIVE_FILE, format!("{name}\n").as_bytes(), false, 0o644) {
                println!("OETD preinstall {filename} {ACTIVE_FILE}: {e}");
            }
        }
        println!("OETD preinstall {filename}: installed {name}");
    }
}

fn preinstall() {
    let dir = Path::new(PREINSTALL_DIR);
    let tars = match preinstall_tars(dir) {
        Ok(t) if t.is_empty() => return,
        Ok(t) => t,
        Err(e) => {
            println!("OETD preinstall {e}");
            return;
        }
    };
    if tars.iter().all(|(name, _)| Path::new(data::DIR).join(PREINSTALLED_DIR).join(name).exists()) {
        return;
    }
    if let Some(r) = data::blocked() {
        println!("OETD preinstall skipped: {r}");
        return;
    }
    if let Err(e) = data::with_rw(|d| {
        seed_from(dir, d);
        Ok(())
    }) {
        println!("OETD preinstall {e}");
    }
}

/// At boot: preinstall any bundled apps, then start the app that was running when the device went down.
pub fn boot(st: &Arc<State>) {
    preinstall();
    link_web();
    if let Some(n) = data::read(ACTIVE_FILE).map(|s| s.trim().to_string()).filter(|n| name_ok(n)) {
        if let Err(e) = start(&n, st, false) {
            println!("OETD app error {n}: {e}");
        }
    }
    state(st);
}

fn list() -> String {
    let active = ACTIVE.lock().unwrap().clone();
    let mut l = vec![];
    for e in fs::read_dir(format!("{}/apps", data::DIR)).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let Ok(c) = fs::read_to_string(format!("{}/app.conf", dir(&n))).map_err(|e| e.to_string()).and_then(|t| parse_conf(&t)) else { continue };
        let web = Path::new(&format!("{}/www", dir(&n))).is_dir();
        l.push(format!(
            "{{\"name\":{},\"version\":{},\"needs\":[{}],\"web\":{},\"active\":{},\"prev\":{}}}",
            esc(&c.name),
            esc(&c.version),
            c.needs.iter().map(|s| esc(s)).collect::<Vec<_>>().join(","),
            if web { esc(&format!("/apps/{n}/")) } else { "null".into() },
            active.as_deref() == Some(n.as_str()),
            Path::new(&prev(data::DIR, &n)).is_dir()
        ));
    }
    format!("{{\"ok\":true,\"apps\":[{}]}}", l.join(","))
}

/// A file name in an app's data: `[A-Za-z0-9_.-]{1,64}`, not starting with a dot.
fn data_name_ok(f: &str) -> bool {
    (1..=64).contains(&f.len()) && !f.starts_with('.') && f.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// `app data <name> …`: the app's own files in oet-data/oetd/apps-data/<name>/ (own cap, data.rs),
/// kept across reboots and app updates, removed with the app. Also readable as plain files there.
fn app_data(name: &str, rest: &str) -> String {
    let dir = format!("{}/apps-data/{name}", data::DIR);
    let mut w = rest.splitn(3, ' ');
    let r = match (w.next().unwrap_or(""), w.next(), w.next()) {
        ("list", None, _) => {
            let l: Vec<String> = fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| {
                let f = e.file_name().into_string().ok().filter(|f| data_name_ok(f) && !f.ends_with(".tmp"))?;
                Some(format!("{{\"file\":{},\"bytes\":{}}}", esc(&f), e.metadata().ok()?.len()))
            }).collect();
            return format!("{{\"ok\":true,\"dir\":{},\"files\":[{}]}}", esc(&dir), l.join(","));
        }
        (_, Some(f), _) if !data_name_ok(f) => Err(format!("file {f}: expected [A-Za-z0-9_.-]{{1,64}}, not starting with a dot")),
        ("get", Some(f), None) => match fs::read(format!("{dir}/{f}")) {
            Ok(b) => return format!("{{\"ok\":true,\"base64\":\"{}\"}}", crate::api::base64(&b)),
            Err(e) => Err(format!("{f}: {e}")),
        },
        ("put", Some(f), Some(b64)) => match crate::api::unbase64(b64) {
            Some(b) => data::with_rw(|d| data::save_in(d, &format!("apps-data/{name}/{f}"), &b, false, 0o644)),
            None => Err("not base64".into()),
        },
        ("delete", Some(f), None) => data::with_rw(|d| match fs::remove_file(format!("{d}/apps-data/{name}/{f}")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{f}: {e}")),
            _ => Ok(()),
        }),
        _ => Err("usage: app data <name> list | get <file> | put <file> <base64> | delete <file>".into()),
    };
    match r {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => crate::api::err(&e),
    }
}

/// `app …` requests (docs/spec/oetd-apps.md §3).
pub fn request(sub: &str, arg: Option<&str>, st: &Arc<State>) -> String {
    let (name, rest) = arg.map_or(("", None), |a| a.split_once(' ').map_or((a, None), |(n, r)| (n, Some(r))));
    let named = |f: &dyn Fn() -> Result<(), String>| if name_ok(name) { f() } else { Err(format!("name {name}: expected [a-z0-9_-]{{1,32}}")) };
    let r = match (sub, arg) {
        ("list", None) => return list(),
        ("install", Some(path)) => install(path, st),
        ("start", Some(_)) => named(&|| start(name, st, true)),
        ("rollback", Some(_)) => named(&|| rollback(name, st)),
        ("stop", None) => {
            stop(st, true);
            Ok(())
        }
        ("remove", Some(_)) => named(&|| {
            if ACTIVE.lock().unwrap().as_deref() == Some(name) {
                stop(st, true);
            }
            data::with_rw(|d| {
                let _ = fs::remove_dir_all(format!("{d}/apps-data/{name}")); // its data goes with it
                let _ = fs::remove_dir_all(prev(d, name));
                fs::remove_dir_all(format!("{d}/apps/{name}")).map_err(|e| format!("{name}: {e}"))
            })
            .map(|_| link_web())
        }),
        ("data", Some(_)) if name_ok(name) => return app_data(name, rest.unwrap_or("")),
        ("logs", Some(_)) => {
            let l = LOGS.lock().unwrap().get(name).map(|q| q.iter().map(|s| esc(s)).collect::<Vec<_>>().join(",")).unwrap_or_default();
            return format!("{{\"ok\":true,\"lines\":[{l}]}}");
        }
        // `app msg <name> app|web <text>`: to the app (it sees it on `subscribe`) or to its web app.
        ("msg", Some(_)) => named(&|| {
            let (to, text) = rest.and_then(|r| r.split_once(' ')).ok_or("usage: app msg <name> app|web <text>")?;
            if to != "app" && to != "web" {
                return Err("usage: app msg <name> app|web <text>".into());
            }
            let text = unesc(text)?;
            if text.len() > MAX_MSG {
                return Err(format!("message over {} KiB", MAX_MSG >> 10));
            }
            let seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
            let mut q = INBOX.lock().unwrap();
            if q.len() == MSGS {
                q.pop_front();
            }
            q.push_back((seq, name.into(), to.into(), text.clone()));
            st.set("app_msg", &format!("{{\"name\":{},\"to\":\"{to}\",\"seq\":{seq},\"msg\":{}}}", esc(name), esc(&text)));
            Ok(())
        }),
        // `app msgs <name> app|web <after seq>`: what a poller has not seen yet.
        ("msgs", Some(_)) => {
            let mut w = rest.unwrap_or("").split(' ');
            let (to, after) = (w.next().unwrap_or(""), w.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0));
            let l: Vec<String> = INBOX.lock().unwrap().iter().filter(|m| m.1 == name && m.2 == to && m.0 > after).map(|m| format!("{{\"seq\":{},\"msg\":{}}}", m.0, esc(&m.3))).collect();
            return format!("{{\"ok\":true,\"seq\":{},\"msgs\":[{}]}}", SEQ.load(Ordering::SeqCst), l.join(","));
        }
        _ => Err("usage: app list | install <dir or .tar> | start <name> | stop | remove <name> | logs <name> | msg <name> app|web <text> | msgs <name> app|web <after seq> | data <name> list|get <file>|put <file> <base64>|delete <file>".into()),
    };
    match r {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => crate::api::err(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_data_refusals() {
        for f in ["../x", ".hidden", "a/b", "", "x y"] {
            assert!(app_data("hello", &format!("get {f}")).contains("\"ok\":false"), "{f}");
        }
        assert!(app_data("hello", "put a.json !!!").contains("not base64"));
        assert!(app_data("hello", "list").starts_with("{\"ok\":true,\"dir\":"));
        assert!(app_data("hello", "bogus").contains("usage: app data"));
        assert!(request("data", Some("../x list"), &Arc::new(State::default())).contains("usage: app"));
    }

    #[test]
    fn conf_rules() {
        let c = parse_conf("# hello\nname=hello\nversion=1.2\nexec=hello.sh\nneeds=buzzer, touch\n").unwrap();
        assert_eq!(c, Conf { name: "hello".into(), version: "1.2".into(), exec: "hello.sh".into(), needs: vec!["buzzer".into(), "touch".into()], local_port: None });
        let c2 = parse_conf("name=hello\nexec=hello.sh\nlocal_port=8000\n").unwrap();
        assert_eq!(c2.local_port, Some(8000));
        assert_eq!(parse_conf("name=a\nexec=x\nlocal_port=1024\n").unwrap().local_port, Some(1024));
        assert_eq!(parse_conf("name=a\nexec=x\nlocal_port=65535\n").unwrap().local_port, Some(65535));
        for bad in ["0", "80", "1023", "65536", "abc", "", "-1"] {
            assert!(parse_conf(&format!("name=a\nexec=x\nlocal_port={bad}\n")).unwrap_err().contains("expected 1024-65535"), "{bad}");
        }
        assert!(parse_conf("exec=x").unwrap_err().contains("missing name"));
        assert!(parse_conf("name=Hello\nexec=x").unwrap_err().contains("expected [a-z0-9_-]"));
        assert!(parse_conf("name=a\nexec=../x").unwrap_err().contains("inside the app"));
        assert!(parse_conf("name=a\nexec=/bin/sh").unwrap_err().contains("inside the app"));
        assert!(parse_conf("name=a\nexec=x\nneeds=nope").unwrap_err().contains("needs nope"));
        assert!(parse_conf("name=a\nexec=x\ncolor=red").unwrap_err().contains("unknown key color"));
        assert!(rel_ok("www/index.html") && !rel_ok("www/../x") && !rel_ok(".hidden") && !rel_ok("a//b"));
        // local_port_in reads installed app.conf and ignores invalid names
        let d = std::env::temp_dir().join(format!("oetd-lp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("apps/demo")).unwrap();
        fs::write(d.join("apps/demo/app.conf"), "name=demo\nexec=run.sh\nlocal_port=8123\n").unwrap();
        assert_eq!(local_port_in(d.to_str().unwrap(), "demo"), Some(8123));
        assert_eq!(local_port_in(d.to_str().unwrap(), "missing"), None);
        assert_eq!(local_port_in(d.to_str().unwrap(), "../demo"), None);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_hello_app_checks() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/hello"));
        let (c, list) = check(root).unwrap();
        assert_eq!(c.name, "hello");
        assert!(list.contains(&("hello.sh".into(), true)), "the program keeps its exec bit: {list:?}");
        assert!(list.iter().any(|(p, _)| p == "www/index.html"));
    }

    #[test]
    fn a_program_without_the_exec_bit_is_refused() {
        let root = std::env::temp_dir().join(format!("oetd-app-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("app.conf"), "name=a\nexec=run.sh\n").unwrap();
        fs::write(root.join("run.sh"), "#!/bin/sh\n").unwrap(); // 0644
        assert!(check(&root).unwrap_err().contains("not executable"));
        fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check(&root).is_ok());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn stop_ends_the_supervisor_of_the_running_start() {
        let g = GEN.load(Ordering::SeqCst);
        stop(&State::default(), false);
        assert_ne!(GEN.load(Ordering::SeqCst), g, "a thread of generation g sees this and leaves");
    }

    #[test]
    fn messages_and_refusals() {
        let st = Arc::new(State::default());
        assert!(request("start", Some("../x"), &st).contains("expected [a-z0-9_-]"));
        assert!(request("start", Some("nope"), &st).contains("not installed"));
        assert!(request("msg", Some("hello robot hi"), &st).contains("usage: app msg"));
        assert_eq!(request("msg", Some(r"hello app hi\nthere"), &st), "{\"ok\":true}");
        let (id, v) = (String::from("app_msg"), st.get("app_msg").unwrap());
        assert!(v.contains("\"to\":\"app\"") && v.contains("\"msg\":\"hi\\nthere\""), "{id} {v}");
        request("msg", Some("hello web pong"), &st);
        let r = request("msgs", Some("hello web 0"), &st);
        assert!(r.contains("\"msg\":\"pong\"") && !r.contains("there"), "only to=web: {r}");
        let seq: u64 = r.split("\"seq\":").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
        assert!(request("msgs", Some(&format!("hello web {seq}")), &st).ends_with("\"msgs\":[]}"));
        assert!(request("bogus", None, &st).contains("usage: app list"));
    }

    fn make_app_tar(work: &Path, name: &str, out_tar: &Path) {
        let src = work.join(format!("src-{name}"));
        fs::create_dir_all(src.join("www")).unwrap();
        fs::write(src.join("app.conf"), format!("name={name}\nversion=1.0\nexec=run.sh\n")).unwrap();
        fs::write(src.join("run.sh"), "#!/bin/sh\necho ok\n").unwrap();
        fs::set_permissions(src.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(src.join("www/index.html"), format!("<h1>{name}</h1>")).unwrap();
        let status = Command::new("tar")
            .args(["-cf", out_tar.to_str().unwrap(), "-C", work.to_str().unwrap(), &format!("src-{name}")])
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn preinstall_seeds_valid_tar_and_writes_active() {
        let base = std::env::temp_dir().join(format!("oetd-seed-valid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (pre, data_dir) = (base.join("preinstall"), base.join("data"));
        fs::create_dir_all(&pre).unwrap();
        make_app_tar(&base, "alpha", &pre.join("01-alpha.tar"));
        make_app_tar(&base, "beta", &pre.join("02-beta.tar"));
        fs::write(pre.join("README.txt"), "ignored").unwrap();

        seed_from(&pre, data_dir.to_str().unwrap());

        assert_eq!(fs::read_to_string(data_dir.join(ACTIVE_FILE)).unwrap(), "alpha\n");
        assert!(data_dir.join("apps/alpha/app.conf").is_file());
        assert!(fs::metadata(data_dir.join("apps/alpha/run.sh")).unwrap().permissions().mode() & 0o111 != 0);
        assert_eq!(fs::read_to_string(data_dir.join("apps/alpha/www/index.html")).unwrap(), "<h1>alpha</h1>");
        assert!(data_dir.join("apps/beta/app.conf").is_file());
        assert_eq!(fs::read_to_string(data_dir.join(".preinstalled/01-alpha.tar")).unwrap(), "alpha\n");
        assert_eq!(fs::read_to_string(data_dir.join(".preinstalled/02-beta.tar")).unwrap(), "beta\n");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn preinstall_is_idempotent_and_preserves_user_active_state() {
        let base = std::env::temp_dir().join(format!("oetd-seed-idem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (pre, data_dir) = (base.join("preinstall"), base.join("data"));
        fs::create_dir_all(&pre).unwrap();
        make_app_tar(&base, "alpha", &pre.join("alpha.tar"));

        seed_from(&pre, data_dir.to_str().unwrap());
        assert_eq!(fs::read_to_string(data_dir.join(ACTIVE_FILE)).unwrap(), "alpha\n");

        // User removes the app and changes app.active; second boot must not re-install or overwrite.
        fs::remove_dir_all(data_dir.join("apps/alpha")).unwrap();
        fs::write(data_dir.join(ACTIVE_FILE), "custom\n").unwrap();
        seed_from(&pre, data_dir.to_str().unwrap());
        assert!(!data_dir.join("apps/alpha").exists());
        assert_eq!(fs::read_to_string(data_dir.join(ACTIVE_FILE)).unwrap(), "custom\n");

        // User clears app.active; second boot must keep it absent.
        fs::remove_file(data_dir.join(ACTIVE_FILE)).unwrap();
        seed_from(&pre, data_dir.to_str().unwrap());
        assert!(!data_dir.join(ACTIVE_FILE).exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn preinstall_handles_corrupt_tar_safely() {
        let base = std::env::temp_dir().join(format!("oetd-seed-corrupt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (pre, data_dir) = (base.join("preinstall"), base.join("data"));
        fs::create_dir_all(&pre).unwrap();
        fs::write(pre.join("01-corrupt.tar"), b"not a valid tar archive").unwrap();
        make_app_tar(&base, "good", &pre.join("02-good.tar"));

        seed_from(&pre, data_dir.to_str().unwrap());

        assert!(!data_dir.join(".preinstalled/01-corrupt.tar").exists());
        assert!(data_dir.join("apps/good/app.conf").is_file());
        assert_eq!(fs::read_to_string(data_dir.join(".preinstalled/02-good.tar")).unwrap(), "good\n");
        assert_eq!(fs::read_to_string(data_dir.join(ACTIVE_FILE)).unwrap(), "good\n");
        let _ = fs::remove_dir_all(&base);
    }
}
