// SSH (dropbear, host keys created in RAM): off unless oet-data/oetd/ssh.conf says enabled=1.
// Public-key login only (this dropbear has no password auth); the keys are oet-data/oetd/authorized_keys,
// read in place by `dropbear -D` (docs/spec/oetd-settings.md).
use crate::{
    api::{esc, unbase64},
    data,
    state::State,
};
use std::{
    fs,
    process::{Command, Stdio},
};

const CONF: &str = "ssh.conf";
const KEYS: &str = "authorized_keys";
const MAX_KEYS: usize = 16;

pub fn enabled(conf: &str) -> bool {
    conf.lines().any(|l| l.trim() == "enabled=1")
}

fn read(name: &str) -> String {
    fs::read_to_string(format!("{}/{name}", data::DIR)).unwrap_or_default()
}

/// `<type> <base64> [comment]`, the base64 blob naming the same type. No options prefix
/// (`command=…`), so a stored key can only log in.
pub fn key_ok(line: &str) -> Result<String, String> {
    const TYPES: [&str; 5] = ["ssh-ed25519", "ssh-rsa", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521"];
    let mut w = line.split_whitespace();
    let (t, b) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    let comment = w.collect::<Vec<_>>().join(" ");
    if !TYPES.contains(&t) {
        return Err(format!("key type {t:?}: expected one of {}", TYPES.join(", ")));
    }
    let blob = unbase64(b).ok_or("key: the second field is not base64")?;
    let n = blob.get(..4).map_or(0, |l| u32::from_be_bytes(l.try_into().unwrap()) as usize);
    if blob.get(4..4 + n) != Some(t.as_bytes()) {
        return Err("key: the blob does not match its type".into());
    }
    if comment.chars().any(|c| c.is_control()) {
        return Err("key: control character in the comment".into());
    }
    Ok([t, b, &comment].join(" ").trim_end().to_string())
}

fn running() -> bool {
    Command::new("pidof").arg("dropbear").stdout(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// dropbear forks into the background, so it outlives an oetd restart.
fn start() -> Result<(), String> {
    if running() {
        return Ok(());
    }
    let _ = fs::create_dir_all("/etc/dropbear");
    let ok = Command::new("dropbear").args(["-R", "-p", "22", "-D", data::DIR]).status().is_ok_and(|s| s.success());
    if ok { Ok(()) } else { Err("dropbear did not start".into()) }
}

fn json() -> String {
    let keys = read(KEYS).lines().filter(|l| !l.trim().is_empty()).count();
    format!("{{\"enabled\":{},\"running\":{},\"keys\":{keys}}}", enabled(&read(CONF)), running())
}

fn save(name: &str, text: &str) -> Result<(), String> {
    data::with_rw(|d| data::save_in(d, name, text.as_bytes(), false, 0o600))
}

/// At boot: dropbear only when enabled.
pub fn boot(st: &State) {
    if enabled(&read(CONF)) {
        if let Err(e) = start() {
            println!("OETD ssh error {e}");
        }
    }
    st.set("ssh", &json());
}

/// `ssh get | on | off | keys | key <public key line> | key-clear`.
pub fn request(sub: &str, arg: Option<&str>, st: &State) -> String {
    let keys = read(KEYS);
    let r = match (sub, arg) {
        ("get", None) => return format!("{{\"ok\":true,\"value\":{}}}", json()),
        ("keys", None) => {
            let l: Vec<String> = keys.lines().filter(|l| !l.trim().is_empty()).map(esc).collect();
            return format!("{{\"ok\":true,\"keys\":[{}]}}", l.join(","));
        }
        ("on", None) if keys.trim().is_empty() => Err("no key: add one with `ssh key <public key>` first".into()),
        ("on", None) => save(CONF, "enabled=1\n").and_then(|_| start()),
        ("off", None) => save(CONF, "enabled=0\n").map(|_| {
            let _ = Command::new("killall").arg("dropbear").status();
        }),
        ("key", Some(line)) => key_ok(line).and_then(|k| {
            let mut all: Vec<&str> = keys.lines().filter(|l| !l.trim().is_empty()).collect();
            if all.contains(&k.as_str()) {
                return Ok(());
            }
            if all.len() == MAX_KEYS {
                return Err(format!("already {MAX_KEYS} keys"));
            }
            all.push(&k);
            save(KEYS, &(all.join("\n") + "\n"))
        }),
        ("key-clear", None) => save(KEYS, ""),
        _ => Err("usage: ssh get | on | off | keys | key <public key> | key-clear".into()),
    };
    match r {
        Ok(()) => {
            st.set("ssh", &json());
            "{\"ok\":true}".into()
        }
        Err(e) => format!("{{\"ok\":false,\"error\":{}}}", esc(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A real ed25519 public key blob (type + 32 key bytes).
    const ED: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cN8Ewt9/GeGJ6c";

    #[test]
    fn enabled_only_when_said() {
        assert!(!enabled(""), "off by default");
        assert!(!enabled("enabled=0\n"));
        assert!(enabled("enabled=1\n"));
    }

    #[test]
    fn keys() {
        assert_eq!(key_ok(&format!("ssh-ed25519 {ED} me@host")).unwrap(), format!("ssh-ed25519 {ED} me@host"));
        assert_eq!(key_ok(&format!("  ssh-ed25519   {ED}  ")).unwrap(), format!("ssh-ed25519 {ED}"));
        assert!(key_ok(&format!("ssh-rsa {ED}")).unwrap_err().contains("does not match"));
        assert!(key_ok(&format!("command=\"sh\" ssh-ed25519 {ED}")).unwrap_err().contains("key type"));
        assert!(key_ok("ssh-ed25519 not*base64").unwrap_err().contains("base64"));
        assert!(key_ok("").is_err());
    }

    #[test]
    fn requests_without_oet_data() {
        let st = State::default();
        assert!(request("on", None, &st).contains("no key"));
        assert!(request("key", Some("bogus"), &st).contains("\"ok\":false"));
        assert!(request("bogus", None, &st).contains("usage: ssh"));
        assert_eq!(request("keys", None, &st), "{\"ok\":true,\"keys\":[]}");
    }
}
