// Updates (docs/spec/oetd-update.md, #13 #14): an app or the OS from a file on the device (uploaded by the
// editor, on a USB stick) or from the latest GitHub release of a repo, private ones read with a token.
// Nothing is written before the file is checked; the OS goes through OpenIPC's sysupgrade.
use crate::{
    api::{err, esc},
    apps, data,
    mcp::{parse, J},
    state::State,
};
use std::{
    fs,
    process::{Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, SystemTime},
};

/// `key=value` lines: app_repo, os_repo, token, tag, auto, auto_os. 0600: it holds the token.
const CONF: &str = "update.conf";
/// The sha256 of the release assets installed last: `app=…`, `os=…`.
const DONE: &str = "update.state";
/// The OS as a release asset or an upload: a plain tar of the two images `sysupgrade` takes.
pub const OS_TAR: &str = "oet213h-os.tar";
const KERNEL: &str = "uImage.hi3516cv500";
const ROOTFS: &str = "rootfs.squashfs.hi3516cv500";
const OS_DIR: &str = "/tmp/oetd-os";
const DL: &str = "/tmp/oetd-download.tar";
const MAX_APP: u64 = 32 << 20;
const MAX_OS: u64 = 48 << 20;
const KEYS: [&str; 7] = ["app_repo", "os_repo", "base_url", "token", "tag", "auto", "auto_os"];

/// Set by the app while a guest uses it (`update busy 1`): no update starts then.
static BUSY: AtomicBool = AtomicBool::new(false);
/// One update at a time.
static RUNNING: Mutex<()> = Mutex::new(());

/// Whether an update is currently running.
pub fn running() -> bool {
    RUNNING.try_lock().is_err()
}

#[cfg(test)]
pub fn lock_for_test() -> std::sync::MutexGuard<'static, ()> {
    RUNNING.lock().unwrap()
}
#[derive(Default)]
struct Status {
    checked: Option<u64>,
    /// (tag, asset name, sha256) of the latest app and OS releases at the last check.
    app: Option<(String, String, String)>,
    os: Option<(String, String, String)>,
    result: String,
    error: String,
}
static STATUS: Mutex<Option<Status>> = Mutex::new(None);

fn status<T>(f: impl FnOnce(&mut Status) -> T) -> T {
    f(STATUS.lock().unwrap().get_or_insert_with(Status::default))
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn kv(name: &str) -> Vec<(String, String)> {
    data::read(name).unwrap_or_default().lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect()
}

fn conf(k: &str) -> String {
    kv(CONF).into_iter().find(|e| e.0 == k).map(|e| e.1).unwrap_or_default()
}

fn save(name: &str, k: &str, v: &str, mode: u32) -> Result<(), String> {
    let mut all: Vec<(String, String)> = kv(name).into_iter().filter(|e| e.0 != k).collect();
    if !v.is_empty() {
        all.push((k.into(), v.into()));
    }
    let text: String = all.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    data::with_rw(|d| data::save_in(d, name, text.as_bytes(), false, mode))
}

/// `owner/name` of a GitHub repo.
fn repo_ok(r: &str) -> bool {
    let ok = |s: &str| (1..=100).contains(&s.len()) && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
    r.split_once('/').is_some_and(|(o, n)| ok(o) && ok(n))
}

fn value_ok(k: &str, v: &str) -> Result<(), String> {
    let good = match k {
        "app_repo" | "os_repo" => v.is_empty() || repo_ok(v),
        "base_url" => v.is_empty() || (v.starts_with("https://") && v.len() <= 200 && !v.chars().any(|c| c.is_control() || c.is_whitespace())),
        "token" => v.len() <= 255 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "tag" => v.len() <= 100 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
        "auto" => v.is_empty() || v == "off" || v.parse::<u8>().is_ok_and(|h| h < 24),
        "auto_os" => ["", "0", "1"].contains(&v),
        _ => return Err(format!("usage: update set {} <value>", KEYS.join("|"))),
    };
    if good { Ok(()) } else { Err(format!("{k}: not a valid value")) }
}

fn os_version() -> String {
    let r = fs::read_to_string("/etc/os-release").unwrap_or_default();
    r.lines().find_map(|l| l.strip_prefix("GITHUB_VERSION=")).unwrap_or("").trim_matches('"').to_string()
}

fn json() -> String {
    let (c, done) = (kv(CONF), kv(DONE));
    let get = |m: &[(String, String)], k: &str| m.iter().find(|e| e.0 == k).map(|e| e.1.clone()).unwrap_or_default();
    let token = get(&c, "token");
    let token = if token.is_empty() { "null".into() } else { esc(&format!("…{}", &token[token.len().saturating_sub(4)..])) };
    let opt = |s: String| if s.is_empty() { "null".into() } else { esc(&s) };
    status(|s| {
        let rel = |r: &Option<(String, String, String)>, k: &str| match r {
            Some((tag, asset, sha)) => format!("{{\"tag\":{},\"asset\":{},\"sha256\":{},\"installed\":{}}}", esc(tag), esc(asset), esc(sha), get(&done, k) == *sha),
            None => "null".into(),
        };
        format!(
            "{{\"app_repo\":{},\"os_repo\":{},\"base_url\":{},\"token\":{token},\"tag\":{},\"auto\":{},\"auto_os\":{},\"os\":{},\"latest\":{{\"app\":{},\"os\":{}}},\"checked\":{},\"busy\":{},\"running\":{},\"result\":{},\"error\":{}}}",
            opt(get(&c, "app_repo")), opt(get(&c, "os_repo")), esc(&base_url()), esc(&tag()), opt(get(&c, "auto")), get(&c, "auto_os") == "1",
            esc(&os_version()), rel(&s.app, "app"), rel(&s.os, "os"), s.checked.map_or("null".into(), |t| t.to_string()),
            BUSY.load(Ordering::SeqCst), RUNNING.try_lock().is_err(), opt(s.result.clone()), opt(s.error.clone()),
        )
    })
}

fn tag() -> String {
    Some(conf("tag")).filter(|t| !t.is_empty()).unwrap_or_else(|| "latest".into())
}

fn base_url() -> String {
    Some(conf("base_url"))
        .filter(|u| !u.is_empty())
        .map(|u| u.trim_end_matches('/').to_string())
        .unwrap_or_else(|| "https://api.github.com".into())
}

fn get(url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    let mut rq = crate::http::agent().get(url).header("Accept", accept).header("X-GitHub-Api-Version", "2022-11-28");
    let token = conf("token");
    if !token.is_empty() {
        rq = rq.header("Authorization", format!("Bearer {token}"));
    }
    let mut r = rq.call().map_err(|e| format!("{url}: {e}"))?;
    if r.status() != 200 {
        let body = r.body_mut().with_config().limit(64 << 10).read_to_string().unwrap_or_default();
        let msg = parse(&body).and_then(|j| j.get("message")?.str().map(String::from)).unwrap_or(body);
        return Err(format!("{url}: HTTP {} {msg}", r.status().as_u16()));
    }
    Ok(r)
}

/// The release's (tag, asset name, API url, size, sha256) for the first asset `pick` takes.
fn release(repo: &str, pick: &dyn Fn(&str) -> bool) -> Result<(String, String, String, u64, String), String> {
    if !repo_ok(repo) {
        return Err("no repo set (update set app_repo|os_repo owner/name)".into());
    }
    let t = tag();
    let base = base_url();
    let url = if t == "latest" { format!("{base}/repos/{repo}/releases/latest") } else { format!("{base}/repos/{repo}/releases/tags/{t}") };
    let body = get(&url, "application/vnd.github+json")?.body_mut().with_config().limit(4 << 20).read_to_string().map_err(|e| e.to_string())?;
    let j = parse(&body).ok_or("the release is not JSON")?;
    let tag = j.get("tag_name").and_then(J::str).unwrap_or("").to_string();
    let Some(J::Arr(assets)) = j.get("assets") else { return Err(format!("{repo} {tag}: no assets")) };
    let a = assets.iter().find(|a| a.get("name").and_then(J::str).is_some_and(pick)).ok_or(format!("{repo} {tag}: no matching asset"))?;
    let s = |k: &str| a.get(k).and_then(J::str).unwrap_or("").to_string();
    let size = match a.get("size") { Some(J::Num(n)) => *n as u64, _ => 0 };
    let sha = s("digest").strip_prefix("sha256:").map(String::from).ok_or(format!("{repo} {tag}: {} has no sha256 digest", s("name")))?;
    Ok((tag, s("name"), s("url"), size, sha))
}

fn sha256(path: &str) -> Result<String, String> {
    let out = Command::new("sha256sum").arg(path).output().map_err(|e| format!("sha256sum: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).split(' ').next().unwrap_or("").to_string())
}

/// The asset into DL, checked against its sha256 before anything uses it.
fn download(url: &str, size: u64, max: u64, sha: &str) -> Result<(), String> {
    if size > max {
        return Err(format!("the asset is {size} bytes, over {} MiB", max >> 20));
    }
    let _ = fs::remove_file(DL);
    let r = (|| {
        let mut body = get(url, "application/octet-stream")?.into_body();
        let mut f = fs::File::create(DL).map_err(|e| format!("{DL}: {e}"))?;
        std::io::copy(&mut body.with_config().limit(max).reader(), &mut f).map_err(|e| format!("download: {e}"))?;
        match sha256(DL)? {
            got if got == sha => Ok(()),
            got => Err(format!("sha256 mismatch: got {got}, the release says {sha}")),
        }
    })();
    if r.is_err() {
        let _ = fs::remove_file(DL);
    }
    r
}

fn check() -> Result<(), String> {
    let app = Some(conf("app_repo")).filter(|r| !r.is_empty()).map(|r| release(&r, &|n| n.ends_with(".tar"))).transpose();
    let os = Some(conf("os_repo")).filter(|r| !r.is_empty()).map(|r| release(&r, &|n| n == OS_TAR)).transpose();
    let strip = |r: Option<(String, String, String, u64, String)>| r.map(|r| (r.0, r.1, r.4));
    status(|s| s.checked = Some(now()));
    let (app, os) = (app?, os?);
    status(|s| (s.app, s.os) = (strip(app), strip(os)));
    Ok(())
}

fn not_busy() -> Result<(), String> {
    if BUSY.load(Ordering::SeqCst) { Err("the app is busy (a guest is using it): try again later".into()) } else { Ok(()) }
}

/// The latest app release: downloaded, checked, installed (the data is kept, the app restarted if it ran).
fn update_app(st: &Arc<State>) -> Result<String, String> {
    not_busy()?;
    let (tag, name, url, size, sha) = release(&conf("app_repo"), &|n| n.ends_with(".tar"))?;
    download(&url, size, MAX_APP, &sha)?;
    let r = apps::install(DL, st);
    let _ = fs::remove_file(DL);
    r?;
    save(DONE, "app", &sha, 0o644)?;
    Ok(format!("installed {name} {tag}"))
}

fn update_os(st: &Arc<State>) -> Result<String, String> {
    not_busy()?;
    let (tag, _, url, size, sha) = release(&conf("os_repo"), &|n| n == OS_TAR)?;
    download(&url, size, MAX_OS, &sha)?;
    save(DONE, "os", &sha, 0o644)?; // before: the reboot comes with sysupgrade
    os_file(DL, true, st)?;
    Ok(format!("installing OS {tag}: the device reboots"))
}

/// Runs one update with the lock held, and keeps its result for `update get`.
fn run(what: &str, st: &Arc<State>, f: fn(&Arc<State>) -> Result<String, String>) -> Result<String, String> {
    let _one = RUNNING.try_lock().map_err(|_| "an update is already running".to_string())?;
    let r = f(st);
    status(|s| match &r {
        Ok(m) => (s.result, s.error) = (m.clone(), String::new()),
        Err(e) => (s.result, s.error) = (format!("{what} update failed"), e.clone()),
    });
    st.set("update", &json());
    r
}

/// The OS from a tar of the two images: unpacked to RAM and checked, then the camera, the app and the
/// streams stop (MPP must be idle before a reboot) and sysupgrade writes kernel and rootfs, then reboots.
/// If sysupgrade gives up before writing, the camera and the app come back.
fn os_file(path: &str, remove: bool, st: &Arc<State>) -> Result<(), String> {
    let _ = fs::remove_dir_all(OS_DIR);
    fs::create_dir_all(OS_DIR).map_err(|e| format!("{OS_DIR}: {e}"))?;
    let ok = Command::new("tar").args(["-xf", path, "-C", OS_DIR, KERNEL, ROOTFS]).status().is_ok_and(|s| s.success());
    if remove {
        let _ = fs::remove_file(path);
    }
    let size = |f: &str| fs::metadata(format!("{OS_DIR}/{f}")).map_or(0, |m| m.len());
    if !ok || size(KERNEL) == 0 || size(ROOTFS) == 0 {
        let _ = fs::remove_dir_all(OS_DIR);
        return Err(format!("{path}: not an OS archive (a tar with {KERNEL} and {ROOTFS})"));
    }
    apps::pause(st);
    crate::stream::shutdown();
    crate::backend::camera::shutdown();
    println!("OETD update: sysupgrade");
    let log = fs::File::create("/tmp/oetd-sysupgrade.log").map_err(|e| e.to_string())?;
    let mut c = Command::new("sysupgrade")
        .args(["-z", &format!("--kernel={OS_DIR}/{KERNEL}"), &format!("--rootfs={OS_DIR}/{ROOTFS}")])
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log)
        .spawn()
        .map_err(|e| format!("sysupgrade: {e}"))?;
    let st = st.clone();
    thread::spawn(move || {
        let rc = c.wait().map_or(-1, |s| s.code().unwrap_or(-1));
        // Still here: no reboot came. Whatever sysupgrade said is in its log.
        let tail = fs::read_to_string("/tmp/oetd-sysupgrade.log").unwrap_or_default().lines().rev().take(3).collect::<Vec<_>>().join(" / ");
        status(|s| (s.result, s.error) = ("OS update failed".into(), format!("sysupgrade rc={rc}: {tail}")));
        let _ = fs::remove_dir_all(OS_DIR);
        let _ = crate::backend::set("camera", "stream on", &st);
        apps::boot(&st);
        st.set("update", &json());
    });
    Ok(())
}

/// The tars at the top of a USB stick (mounted for this), with what each holds.
fn usb(st: &Arc<State>) -> Result<String, String> {
    crate::backend::set("usb", "mount", st)?;
    let mut l = vec![];
    for m in fs::read_dir("/run/usb").into_iter().flatten().flatten() {
        for f in fs::read_dir(m.path()).into_iter().flatten().flatten() {
            let p = f.path().to_string_lossy().to_string();
            if !p.ends_with(".tar") {
                continue;
            }
            let list = Command::new("tar").args(["-tf", &p]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let kind = if list.lines().any(|n| n == ROOTFS) { "os" } else if list.lines().any(|n| n == "app.conf" || n.ends_with("/app.conf")) { "app" } else { continue };
            l.push(format!("{{\"path\":{},\"kind\":\"{kind}\",\"bytes\":{}}}", esc(&p), f.metadata().map_or(0, |m| m.len())));
        }
    }
    Ok(format!("{{\"ok\":true,\"files\":[{}]}}", l.join(",")))
}

/// Daily (and at boot) when `auto` is an hour (UTC): check, then install the app release if it is not the one
/// installed, and the OS too with `auto_os=1`. A busy app moves it to the next 10-minute tick.
pub fn boot(st: &Arc<State>) {
    st.set("update", &json());
    let st = st.clone();
    thread::spawn(move || {
        let (mut due, mut day) = (true, 0);
        thread::sleep(Duration::from_secs(60)); // the network first
        loop {
            let (t, auto) = (now(), conf("auto"));
            if let Ok(h) = auto.parse::<u64>() {
                if t / 3600 % 24 == h && t / 86400 != day {
                    (due, day) = (true, t / 86400);
                }
                if due && !BUSY.load(Ordering::SeqCst) && check().is_ok() {
                    due = false;
                    let done = kv(DONE);
                    let new = |k: &str, r: Option<(String, String, String)>| r.is_some_and(|r| !done.iter().any(|e| e.0 == k && e.1 == r.2));
                    let (app, os) = status(|s| (s.app.clone(), s.os.clone()));
                    if new("app", app) && run("app", &st, update_app).is_err() {
                        due = BUSY.load(Ordering::SeqCst); // again at the next tick
                    }
                    if conf("auto_os") == "1" && new("os", os) {
                        let _ = run("OS", &st, update_os);
                    }
                }
            }
            thread::sleep(Duration::from_secs(600));
        }
    });
}

/// `update …` requests (docs/spec/oetd-update.md).
pub fn request(sub: &str, arg: Option<&str>, st: &Arc<State>) -> String {
    let ok = |m: String| format!("{{\"ok\":true,\"result\":{},\"value\":{}}}", esc(&m), json());
    let r = match (sub, arg) {
        ("get", None) => return format!("{{\"ok\":true,\"value\":{}}}", json()),
        ("set", Some(a)) => {
            let (k, v) = a.split_once(' ').unwrap_or((a, ""));
            value_ok(k, v.trim()).and_then(|_| save(CONF, k, v.trim(), 0o600)).map(|_| format!("{k} saved"))
        }
        ("check", None) => check().map(|_| "checked".into()),
        ("app", None) => run("app", st, update_app),
        ("os", None) => run("OS", st, update_os),
        ("os-file", Some(p)) => match RUNNING.try_lock() {
            Err(_) => Err("an update is already running".into()),
            Ok(_one) => not_busy().and_then(|_| os_file(p, p.starts_with("/tmp/oetd-upload"), st)).map(|_| "installing the OS: the device reboots".into()),
        },
        ("busy", Some(v @ ("0" | "1"))) => {
            BUSY.store(v == "1", Ordering::SeqCst);
            Ok(format!("busy {v}"))
        }
        ("usb", None) => return usb(st).unwrap_or_else(|e| err(&e)),
        _ => Err("usage: update get | set <key> <value> | check | app | os | os-file <path> | busy 0|1 | usb".into()),
    };
    st.set("update", &json());
    r.map_or_else(|e| err(&e), ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_checked_before_any_write() {
        assert!(repo_ok("bdherouville/oet213h-photobooth") && !repo_ok("noslash") && !repo_ok("a/b/c") && !repo_ok("a/../b") && !repo_ok("a/.."));
        assert!(!repo_ok("a/b c") && !repo_ok("/b") && !repo_ok("a/"));
        for (k, v) in [("app_repo", "o/n"), ("app_repo", ""), ("token", "github_pat_11AB"), ("tag", "v1.2"), ("auto", "3"), ("auto", "off"), ("auto_os", "1")] {
            assert!(value_ok(k, v).is_ok(), "{k}={v}");
        }
        for (k, v) in [("app_repo", "x"), ("token", "a b"), ("token", "a\nb"), ("tag", "../x"), ("auto", "24"), ("auto_os", "yes")] {
            assert!(value_ok(k, v).is_err(), "{k}={v}");
        }
        assert!(value_ok("nope", "1").unwrap_err().starts_with("usage: update set"));
        let st = Arc::new(State::default());
        assert!(request("set", Some("token a;b"), &st).contains("\"ok\":false"));
        assert!(request("bogus", None, &st).contains("usage: update get"));
        assert!(request("busy", Some("2"), &st).contains("usage"));
    }

    #[test]
    fn a_file_that_is_not_an_os_archive_is_refused_before_anything_stops() {
        let st = Arc::new(State::default());
        let r = request("os-file", Some("/nonexistent.tar"), &st);
        assert!(r.contains("not an OS archive"), "{r}");
        request("busy", Some("1"), &st);
        assert!(request("os-file", Some("/nonexistent.tar"), &st).contains("busy"));
        assert!(request("get", None, &st).contains("\"busy\":true"));
        request("busy", Some("0"), &st);
    }
}
