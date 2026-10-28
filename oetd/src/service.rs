// Service binaries on oet-data (docs/spec/oetd-services.md §1): oetd/services/<name>/ holds the
// binary <name>, its verified `sha256` and, while enabled, `args` (one argv entry per line). oetd
// runs every enabled service from boot and restarts it 5 s after any exit. A binary reaches the
// device staged in /tmp (tools/oet push) and is copied in by `service install` after a sha256 check.
use crate::{
    api::{err, esc, unesc},
    data,
    layout::name_ok,
};
use std::{
    collections::BTreeMap,
    fs,
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::Duration,
};

/// name -> pid of the running process (0 = between restarts), for every supervised service.
static RUN: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());

fn dir(name: &str) -> String {
    format!("{}/services/{name}", data::DIR)
}

fn args(name: &str) -> Option<Vec<String>> {
    Some(fs::read_to_string(format!("{}/args", dir(name))).ok()?.lines().map(String::from).collect())
}

/// Starts the supervisor of `name` unless one runs; it stops once `args` is gone.
fn supervise(name: &str) {
    if RUN.lock().unwrap().insert(name.into(), 0).is_some() {
        return;
    }
    let name = name.to_string();
    thread::spawn(move || {
        while let Some(a) = args(&name) {
            let bin = format!("{}/{name}", dir(&name));
            match Command::new(&bin).args(&a).current_dir("/tmp").stdin(Stdio::null()).spawn() {
                Ok(mut c) => {
                    println!("OETD service {name} started pid {}", c.id());
                    RUN.lock().unwrap().insert(name.clone(), c.id());
                    let rc = c.wait().map_or(-1, |s| s.code().unwrap_or(-1));
                    RUN.lock().unwrap().insert(name.clone(), 0);
                    println!("OETD service {name} exited rc={rc}");
                }
                Err(e) => println!("OETD service {name}: {bin}: {e}"),
            }
            thread::sleep(Duration::from_secs(5));
        }
        RUN.lock().unwrap().remove(&name);
    });
}

fn kill(name: &str) {
    if let Some(&pid) = RUN.lock().unwrap().get(name) {
        crate::ffi::kill(pid as i32, 15);
    }
}

/// One process kept running while `on`: the editor's httpd and the MCP server. It restarts 1 s
/// after any exit; `start` while it runs kills the process, so the new one reads the new settings.
pub struct Super {
    name: &'static str,
    on: std::sync::atomic::AtomicBool,
    /// (a supervisor thread exists, pid of the process or 0), under one lock so a restart
    /// cannot slip between the thread's last look at `on` and its exit.
    run: Mutex<(bool, u32)>,
}

impl Super {
    pub const fn new(name: &'static str) -> Self {
        Super { name, on: std::sync::atomic::AtomicBool::new(false), run: Mutex::new((false, 0)) }
    }
    pub fn pid(&self) -> u32 {
        self.run.lock().unwrap().1
    }
    pub fn kill(&self) {
        crate::ffi::kill(self.pid() as i32, 15);
    }
    pub fn stop(&self) {
        self.on.store(false, std::sync::atomic::Ordering::SeqCst);
        self.kill();
    }
    pub fn start(&'static self, spawn: fn() -> std::io::Result<std::process::Child>) {
        self.on.store(true, std::sync::atomic::Ordering::SeqCst);
        if std::mem::replace(&mut self.run.lock().unwrap().0, true) {
            return self.kill();
        }
        thread::spawn(move || loop {
            match spawn() {
                Ok(mut c) => {
                    self.run.lock().unwrap().1 = c.id();
                    let _ = c.wait();
                    self.run.lock().unwrap().1 = 0;
                }
                Err(e) => println!("OETD {} error: {e}", self.name),
            }
            thread::sleep(Duration::from_secs(1));
            let mut g = self.run.lock().unwrap();
            if !self.on.load(std::sync::atomic::Ordering::SeqCst) {
                g.0 = false;
                return;
            }
        });
    }
}

/// Every enabled service, at start.
pub fn boot() {
    for e in fs::read_dir(format!("{}/services", data::DIR)).into_iter().flatten().flatten() {
        if let Some(n) = e.file_name().to_str().filter(|n| name_ok(n) && args(n).is_some()) {
            supervise(n);
        }
    }
}

/// SIGTERM to every service, when oetd stops.
pub fn shutdown() {
    let names: Vec<String> = RUN.lock().unwrap().keys().cloned().collect();
    names.iter().for_each(|n| kill(n));
}

fn sha256(path: &str) -> Result<String, String> {
    let out = Command::new("sha256sum").args(["--", path]).output().map_err(|e| format!("sha256sum: {e}"))?;
    let h = String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap_or("").to_string();
    if !out.status.success() || h.len() != 64 {
        return Err(format!("sha256sum {path} failed"));
    }
    Ok(h)
}

fn list() -> String {
    let run = RUN.lock().unwrap().clone();
    let mut l = vec![];
    for e in fs::read_dir(format!("{}/services", data::DIR)).into_iter().flatten().flatten() {
        let Some(n) = e.file_name().to_str().filter(|n| name_ok(n)).map(String::from) else { continue };
        let d = dir(&n);
        let bytes = fs::metadata(format!("{d}/{n}")).map_or(0, |m| m.len());
        let sha = fs::read_to_string(format!("{d}/sha256")).unwrap_or_default();
        let a = args(&n).map_or("null".into(), |a| format!("[{}]", a.iter().map(|s| esc(s)).collect::<Vec<_>>().join(",")));
        l.push(format!(
            "{{\"name\":{},\"bytes\":{bytes},\"sha256\":{},\"args\":{a},\"pid\":{}}}",
            esc(&n),
            esc(sha.trim()),
            run.get(&n).filter(|p| **p > 0).map_or("null".into(), u32::to_string)
        ));
    }
    format!("{{\"ok\":true,\"services\":[{}]}}", l.join(","))
}

/// `service …` requests (docs/spec/oetd-services.md §1). Socket-only: the editor's CGI refuses them.
pub fn request(sub: &str, arg: Option<&str>) -> String {
    let (name, rest) = arg.map_or(("", None), |a| a.split_once(' ').map_or((a, None), |(n, r)| (n, Some(r))));
    if sub != "list" && !name_ok(name) {
        return err(&format!("name {name}: expected [a-z0-9_-]{{1,32}}"));
    }
    let r: Result<(), String> = match (sub, rest) {
        ("list", None) => return list(),
        ("install", Some(r)) => match r.split_once(' ') {
            Some((path, want)) => (|| {
                let got = sha256(path)?;
                if got != want.trim() {
                    return Err(format!("{path}: sha256 is {got}"));
                }
                let bin = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let n = format!("services/{name}");
                data::with_rw(|d| {
                    data::save_in(d, &format!("{n}/{name}"), &bin, false, 0o755)?;
                    data::save_in(d, &format!("{n}/sha256"), format!("{got}\n").as_bytes(), false, 0o644)
                })?;
                kill(name); // a running one restarts on the new binary
                Ok(())
            })(),
            None => Err("usage: service install <name> <staged file> <sha256>".into()),
        },
        ("enable", _) if fs::metadata(format!("{}/{name}", dir(name))).is_err() => Err(format!("service {name} is not installed")),
        ("enable", r) => unesc(r.unwrap_or("")).and_then(|a| {
            data::with_rw(|d| data::save_in(d, &format!("services/{name}/args"), a.as_bytes(), false, 0o644))?;
            kill(name); // new args: restart
            supervise(name);
            Ok(())
        }),
        ("disable", None) => data::remove(&format!("services/{name}/args")).map(|_| kill(name)),
        ("remove", None) => data::with_rw(|d| fs::remove_dir_all(format!("{d}/services/{name}")).map_err(|e| format!("{name}: {e}"))).map(|_| kill(name)),
        _ => Err("usage: service list | install <name> <staged file> <sha256> | enable <name> [<args, one per line, escaped as ui text>] | disable <name> | remove <name>".into()),
    };
    match r {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => err(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::request;

    #[test]
    fn refused_before_any_write() {
        for n in ["../x", "a/b", "", "UP"] {
            for sub in ["install", "enable", "disable", "remove"] {
                let r = request(sub, Some(&format!("{n} /tmp/x 00")));
                assert!(r.contains("expected [a-z0-9_-]"), "{sub} {n}: {r}");
            }
        }
        assert!(request("install", Some("go2rtc /nonexistent 00")).contains("sha256sum /nonexistent failed"));
        assert!(request("install", Some("go2rtc")).contains("usage: service list | install"));
        assert!(request("enable", Some("go2rtc")).contains("is not installed"));
        assert_eq!(request("list", None), "{\"ok\":true,\"services\":[]}");
        assert!(request("bogus", Some("x")).contains("usage: service list"));
    }
}
