// The web editor (docs/spec/oetd-ui.md §5): BusyBox httpd on port 80 with Basic auth from
// oet-data/oetd/httpd.conf. Its two files are part of this binary and written to /run/oetd/www,
// in the RAM rootfs. No password = no server.
use crate::{api::esc, data, state::State};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::Duration,
};

const WWW: &str = "/run/oetd/www";
const CONF: &str = "httpd.conf";
const INDEX: &[u8] = include_bytes!("../www/index.html");
const CGI: &[u8] = include_bytes!("../www/oetd.cgi");

/// Whether httpd should run; the supervisor thread restarts it while this is set.
static ON: AtomicBool = AtomicBool::new(false);
static SUPERVISED: AtomicBool = AtomicBool::new(false);
/// pid of the running httpd, 0 = none.
static PID: AtomicU32 = AtomicU32::new(0);

pub fn user_ok(u: &str) -> bool {
    (1..=32).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// LAN-only ACL, then one user for every path.
pub fn conf_text(user: &str, hash: &str) -> String {
    format!("A:10.0.0.0/8\nA:172.16.0.0/12\nA:192.168.0.0/16\nD:*\n/:{user}:{hash}\n")
}

fn conf() -> Option<String> {
    fs::read_to_string(format!("{}/{CONF}", data::DIR)).ok()
}

/// The user of an httpd.conf written by conf_text().
pub fn user_of(conf: &str) -> Option<&str> {
    conf.lines().find_map(|l| l.strip_prefix("/:")?.split(':').next())
}

/// BusyBox mkpasswd, the password on stdin so it never shows in `ps`.
fn hash(pw: &str) -> Result<String, String> {
    let e = |e: std::io::Error| format!("mkpasswd: {e}");
    let mut p = Command::new("mkpasswd").args(["-m", "md5"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(e)?;
    p.stdin.take().unwrap().write_all(pw.as_bytes()).map_err(e)?;
    let out = p.wait_with_output().map_err(e)?;
    let h = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || !h.starts_with("$1$") {
        return Err(format!("mkpasswd gave {h:?}"));
    }
    Ok(h)
}

fn files() -> std::io::Result<()> {
    fs::create_dir_all(format!("{WWW}/cgi-bin"))?;
    fs::write(format!("{WWW}/index.html"), INDEX)?;
    let cgi = format!("{WWW}/cgi-bin/oetd");
    fs::write(&cgi, CGI)?;
    fs::set_permissions(cgi, fs::Permissions::from_mode(0o755))?;
    crate::apps::link_web();
    Ok(())
}

/// Starts the supervisor once; it runs `httpd -f` and restarts it 1 s after any exit while ON.
fn start() -> Result<(), String> {
    files().map_err(|e| format!("{WWW}: {e}"))?;
    ON.store(true, Ordering::SeqCst);
    if SUPERVISED.swap(true, Ordering::SeqCst) {
        kill(); // a new password: the supervisor starts httpd again with it
        return Ok(());
    }
    thread::spawn(|| {
        while ON.load(Ordering::SeqCst) {
            let conf = format!("{}/{CONF}", data::DIR);
            match Command::new("httpd").args(["-f", "-p", "80", "-r", "oetd", "-h", WWW, "-c", &conf]).stdin(Stdio::null()).spawn() {
                Ok(mut c) => {
                    PID.store(c.id(), Ordering::SeqCst);
                    let _ = c.wait();
                    PID.store(0, Ordering::SeqCst);
                }
                Err(e) => println!("OETD editor error httpd: {e}"),
            }
            thread::sleep(Duration::from_secs(1));
        }
        SUPERVISED.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// The supervisor's wait() returns, and it restarts httpd only while ON.
fn kill() {
    let pid = PID.load(Ordering::SeqCst);
    if pid != 0 {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
}

fn json() -> String {
    let c = conf();
    let user = c.as_deref().and_then(user_of).map_or("null".into(), esc);
    format!("{{\"enabled\":{},\"running\":{},\"user\":{user}}}", c.is_some(), PID.load(Ordering::SeqCst) != 0)
}

/// At boot: the server only if a password was set before.
pub fn boot(st: &State) {
    if conf().is_some() {
        if let Err(e) = start() {
            println!("OETD editor error {e}");
        }
    }
    st.set("editor", &json());
}

/// `editor get | password <user> <password> | off`. Socket only: the CGI refuses `editor`.
pub fn request(sub: &str, arg: Option<&str>, st: &State) -> String {
    let r = match (sub, arg) {
        ("get", None) => return format!("{{\"ok\":true,\"value\":{}}}", json()),
        ("password", Some(a)) => match a.split_once(' ') {
            Some((u, _)) if !user_ok(u) => Err(format!("user {u}: expected [a-z0-9_]{{1,32}}")),
            Some((_, pw)) if pw.len() < 8 => Err("password: at least 8 characters".into()),
            Some((u, pw)) => hash(pw).and_then(|h| {
                data::with_rw(|d| data::save_in(d, CONF, conf_text(u, &h).as_bytes(), false, 0o600)).and_then(|_| start())
            }),
            None => Err("usage: editor password <user> <password>".into()),
        },
        ("off", None) => data::with_rw(|d| match fs::remove_file(format!("{d}/{CONF}")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{CONF}: {e}")),
            _ => Ok(()),
        })
        .map(|_| {
            ON.store(false, Ordering::SeqCst);
            kill();
        }),
        _ => Err("usage: editor get | password <user> <password> | off".into()),
    };
    match r {
        Ok(()) => {
            st.set("editor", &json());
            "{\"ok\":true}".into()
        }
        Err(e) => format!("{{\"ok\":false,\"error\":{}}}", esc(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_and_user() {
        let c = conf_text("admin", "$1$ab$xyz");
        assert!(c.ends_with("D:*\n/:admin:$1$ab$xyz\n") && c.starts_with("A:10.0.0.0/8\n"));
        assert_eq!(user_of(&c), Some("admin"));
        assert!(user_ok("admin_2") && !user_ok("Admin") && !user_ok("a:b") && !user_ok(""));
    }

    #[test]
    fn requests_refused_before_any_write() {
        let st = State::default();
        assert!(request("password", Some("Bad pw12345678"), &st).contains("expected [a-z0-9_]"));
        assert!(request("password", Some("admin short"), &st).contains("at least 8"));
        assert!(request("password", Some("admin"), &st).contains("usage"));
        assert!(request("bogus", None, &st).contains("usage: editor"));
    }

    #[test]
    fn cgi_allow_list() {
        let cgi = std::str::from_utf8(CGI).unwrap();
        let allow: Vec<&str> = cgi.lines().filter(|l| l.ends_with(") printf '%s\\n' \"$req\" | /bin/nc -U /run/oetd.sock ;;")).collect();
        assert_eq!(allow.len(), 1, "one allow-list line");
        assert!(allow[0].starts_with("describe|get|set|ui|ssh|app)"), "editor must stay socket-only: {}", allow[0]);
    }
}
