// Generic USB Wi-Fi management (L2): scan, connect, disconnect, forget, and auto-connect at boot.
// Works with any Linux wireless interface (wlan0) using wpa_supplicant + wpa_cli + udhcpc.
// Saved credentials live in oet-data/oetd/wifi.conf (mode 0600); PSK is never returned or logged.
use crate::{
    api::{err, esc},
    data, ffi,
    state::State,
};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

const CONF: &str = "wifi.conf";
const CTRL_DIR: &str = "/run/wpa_supplicant";
const RUNTIME_CONF: &str = "/run/wpa_supplicant.conf";
const IFACE: &str = "wlan0";

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub ssid: String,
    pub rssi: i32,
    pub freq: u32,
    pub secure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Creds {
    pub ssid: String,
    pub psk: String,
}

fn find_bin(name: &str) -> String {
    for dir in ["/run/wifi", "/usr/sbin", "/sbin", "/usr/bin", "/bin"] {
        let p = format!("{dir}/{name}");
        if Path::new(&p).exists() {
            return p;
        }
    }
    name.to_string()
}

fn iface_present() -> bool {
    Path::new(&format!("/sys/class/net/{IFACE}")).exists()
}

fn read_sys(sub: &str) -> Option<String> {
    fs::read_to_string(format!("/sys/class/net/{IFACE}/{sub}"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Validate SSID/PSK for safe inclusion in wpa_supplicant.conf (no control characters).
pub fn validate_creds(ssid: &str, psk: &str) -> Result<Creds, String> {
    let ssid = ssid.trim();
    if ssid.is_empty() || ssid.len() > 64 {
        return Err("ssid must be 1..64 bytes".into());
    }
    if ssid.chars().any(|c| c.is_control()) {
        return Err("ssid contains control characters".into());
    }
    if !psk.is_empty() && (psk.len() < 8 || psk.len() > 63) {
        return Err("psk must be empty (open network) or 8..63 characters".into());
    }
    if psk.chars().any(|c| c.is_control()) {
        return Err("psk contains control characters".into());
    }
    Ok(Creds {
        ssid: ssid.to_string(),
        psk: psk.to_string(),
    })
}

fn wpa_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

/// Build runtime wpa_supplicant.conf text. When `creds` is None, creates an idle scan-only config.
pub fn render_wpa_conf(creds: Option<&Creds>) -> String {
    let mut out = format!("ctrl_interface={CTRL_DIR}\nupdate_config=0\n");
    if let Some(c) = creds {
        out.push_str("network={\n");
        out.push_str(&format!("    ssid=\"{}\"\n", wpa_escape(&c.ssid)));
        if c.psk.is_empty() {
            out.push_str("    key_mgmt=NONE\n");
        } else {
            out.push_str(&format!("    psk=\"{}\"\n", wpa_escape(&c.psk)));
        }
        out.push_str("    scan_ssid=1\n");
        out.push_str("}\n");
    }
    out
}

/// Serialize credentials for oet-data/oetd/wifi.conf (line 1: ssid=..., line 2: psk=...).
pub fn encode_saved(c: &Creds) -> String {
    format!("ssid={}\npsk={}\n", c.ssid, c.psk)
}

/// Parse oet-data/oetd/wifi.conf.
pub fn decode_saved(text: &str) -> Option<Creds> {
    let mut ssid = None;
    let mut psk = String::new();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("ssid=") {
            ssid = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("psk=") {
            psk = v.to_string();
        }
    }
    let ssid = ssid.filter(|s| !s.is_empty())?;
    validate_creds(&ssid, &psk).ok()
}

/// Parse `wifi connect` argument:
/// - `json {"ssid":"...","psk":"..."}` (safe for spaces/UTF-8)
/// - `<ssid>` or `<ssid> <psk>` (CLI convenience for space-free SSIDs)
pub fn parse_connect_arg(arg: &str) -> Result<Creds, String> {
    let arg = arg.trim();
    if let Some(raw) = arg.strip_prefix("json ") {
        let ssid = extract_json_str(raw, "ssid").ok_or("missing json ssid")?;
        let psk = extract_json_str(raw, "psk").unwrap_or_default();
        return validate_creds(&ssid, &psk);
    }
    let mut parts = arg.splitn(2, ' ');
    let ssid = parts.next().unwrap_or("");
    let psk = parts.next().unwrap_or("");
    validate_creds(ssid, psk)
}

fn extract_json_str(raw: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let idx = raw.find(&pat)?;
    let rest = raw[idx + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

/// Decode wpa_cli `\xNN` UTF-8 escapes in SSIDs.
fn decode_wpa_ssid(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() && bytes[i + 1] == b'x' {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 2..i + 4]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse `wpa_cli scan_results` output, deduplicating by SSID (keeping strongest RSSI) and sorting.
pub fn parse_scan_results(raw: &str) -> Vec<Network> {
    let mut best: HashMap<String, Network> = HashMap::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let freq: u32 = cols[1].trim().parse().unwrap_or(0);
        let rssi: i32 = cols[2].trim().parse().unwrap_or(-100);
        let flags = cols[3];
        let ssid = decode_wpa_ssid(cols[4].trim());
        if ssid.is_empty() || ssid.starts_with("\\x00") || ssid.chars().all(|c| c == '\0') {
            continue;
        }
        let secure = flags.contains("WPA") || flags.contains("WEP") || flags.contains("RSN");
        let entry = Network {
            ssid: ssid.clone(),
            rssi,
            freq,
            secure,
        };
        match best.get(&ssid) {
            Some(prev) if prev.rssi >= entry.rssi => {}
            _ => {
                best.insert(ssid, entry);
            }
        }
    }
    let mut list: Vec<Network> = best.into_values().collect();
    list.sort_by(|a, b| b.rssi.cmp(&a.rssi).then_with(|| a.ssid.cmp(&b.ssid)));
    list
}

fn wpa_cli(args: &[&str]) -> Option<String> {
    let out = Command::new(find_bin("wpa_cli"))
        .args(["-p", CTRL_DIR, "-i", IFACE])
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn wpa_running() -> bool {
    Path::new(&format!("{CTRL_DIR}/{IFACE}")).exists()
        && wpa_cli(&["ping"]).is_some_and(|s| s.trim() == "PONG")
}

fn stop_wifi() {
    let _ = Command::new("killall").arg("wpa_supplicant").stdout(Stdio::null()).stderr(Stdio::null()).status();
    // Stop any udhcpc specifically bound to wlan0 via its pidfile
    if let Ok(pid) = fs::read_to_string("/run/udhcpc-wlan0.pid") {
        let _ = Command::new("kill").arg(pid.trim()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = fs::remove_file("/run/udhcpc-wlan0.pid");
    }
    let _ = fs::remove_file(format!("{CTRL_DIR}/{IFACE}"));
}

fn start_wpa(creds: Option<&Creds>) -> Result<(), String> {
    if !iface_present() {
        return Err("no wifi adapter detected (wlan0 absent)".into());
    }
    let _ = fs::create_dir_all(CTRL_DIR);
    let _ = Command::new("ip").args(["link", "set", IFACE, "up"]).status();
    stop_wifi();

    let conf = render_wpa_conf(creds);
    fs::write(RUNTIME_CONF, conf).map_err(|e| format!("write {RUNTIME_CONF}: {e}"))?;

    // Try nl80211 first if available, else wext (our static wpa_supplicant uses wext).
    let bin = find_bin("wpa_supplicant");
    let ok = Command::new(&bin)
        .args(["-B", "-D", "wext", "-i", IFACE, "-c", RUNTIME_CONF])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("wpa_supplicant failed to start".into());
    }

    // Wait briefly for control socket
    for _ in 0..20 {
        if wpa_running() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    if creds.is_some() {
        let _ = Command::new("udhcpc")
            .args(["-i", IFACE, "-p", "/run/udhcpc-wlan0.pid", "-b"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}

fn status_json() -> String {
    let present = iface_present();
    let saved_ssid = data::read(CONF)
        .and_then(|t| decode_saved(&t))
        .map(|c| c.ssid);
    if !present {
        return format!(
            "{{\"present\":false,\"iface\":{},\"state\":\"absent\",\"ssid\":null,\"ip\":null,\"mac\":null,\"saved_ssid\":{}}}",
            esc(IFACE),
            saved_ssid.as_deref().map_or("null".into(), esc)
        );
    }

    let mac = read_sys("address");
    let ip = ffi::ipv4(IFACE);
    let mut state = "disconnected".to_string();
    let mut active_ssid: Option<String> = None;

    if let Some(raw) = wpa_cli(&["status"]) {
        for line in raw.lines() {
            if let Some(v) = line.strip_prefix("wpa_state=") {
                state = match v.trim() {
                    "COMPLETED" => "connected".into(),
                    "ASSOCIATING" | "ASSOCIATED" | "4WAY_HANDSHAKE" | "GROUP_HANDSHAKE" | "AUTHENTICATING" => {
                        "connecting".into()
                    }
                    _ => "disconnected".into(),
                };
            } else if let Some(v) = line.strip_prefix("ssid=") {
                if !v.trim().is_empty() {
                    active_ssid = Some(decode_wpa_ssid(v.trim()));
                }
            }
        }
    }

    format!(
        "{{\"present\":true,\"iface\":{},\"state\":{},\"ssid\":{},\"ip\":{},\"mac\":{},\"saved_ssid\":{}}}",
        esc(IFACE),
        esc(&state),
        active_ssid.as_deref().map_or("null".into(), esc),
        ip.as_deref().map_or("null".into(), esc),
        mac.as_deref().map_or("null".into(), esc),
        saved_ssid.as_deref().map_or("null".into(), esc)
    )
}

fn save_creds(c: &Creds) -> Result<(), String> {
    let body = encode_saved(c);
    data::with_rw(|d| data::save_in(d, CONF, body.as_bytes(), false, 0o600))
}

fn clear_creds() -> Result<(), String> {
    data::with_rw(|d| {
        let p = Path::new(d).join(CONF);
        if p.exists() {
            fs::remove_file(&p).map_err(|e| format!("remove {}: {e}", p.display()))?;
        }
        Ok(())
    })
}

/// Auto-connect saved Wi-Fi at boot (non-blocking background thread).
pub fn boot(st: &Arc<State>) {
    st.set("wifi", &status_json());
    let st = st.clone();
    thread::spawn(move || {
        // Give USB hub/dongle a moment to finish enumerating if just booted
        for _ in 0..10 {
            if iface_present() {
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
        if !iface_present() {
            st.set("wifi", &status_json());
            return;
        }
        if let Some(creds) = data::read(CONF).and_then(|t| decode_saved(&t)) {
            let _guard = LOCK.lock().unwrap();
            match start_wpa(Some(&creds)) {
                Ok(()) => println!("OETD wifi auto-connect started ssid={}", creds.ssid),
                Err(e) => println!("OETD wifi auto-connect error: {e}"),
            }
        }
        st.set("wifi", &status_json());
    });
}

/// `wifi status | scan | connect <ssid> [psk] | connect json {"ssid":...,"psk":...} | disconnect | forget`
pub fn request(sub: &str, arg: Option<&str>, st: &Arc<State>) -> String {
    match (sub, arg) {
        ("status" | "get", None) => {
            let j = status_json();
            st.set("wifi", &j);
            format!("{{\"ok\":true,\"value\":{j}}}")
        }
        ("scan", None) => {
            let _guard = LOCK.lock().unwrap();
            if !iface_present() {
                return err("no wifi adapter detected (wlan0 absent)");
            }
            if !wpa_running() {
                let saved = data::read(CONF).and_then(|t| decode_saved(&t));
                if let Err(e) = start_wpa(saved.as_ref()) {
                    return err(&e);
                }
            }
            let _ = wpa_cli(&["scan"]);
            thread::sleep(Duration::from_millis(3200));
            let raw = match wpa_cli(&["scan_results"]) {
                Some(r) => r,
                None => return err("wifi scan_results failed"),
            };
            let nets = parse_scan_results(&raw);
            let items: Vec<String> = nets
                .iter()
                .map(|n| {
                    format!(
                        "{{\"ssid\":{},\"rssi\":{},\"freq\":{},\"secure\":{}}}",
                        esc(&n.ssid),
                        n.rssi,
                        n.freq,
                        n.secure
                    )
                })
                .collect();
            format!("{{\"ok\":true,\"networks\":[{}]}}", items.join(","))
        }
        ("connect", Some(raw_arg)) => {
            let creds = match parse_connect_arg(raw_arg) {
                Ok(c) => c,
                Err(e) => return err(&e),
            };
            let _guard = LOCK.lock().unwrap();
            if let Err(e) = save_creds(&creds) {
                // On RAM-only boot without rw oet-data, still connect in RAM and log warning
                println!("OETD wifi save warning: {e}");
            }
            if let Err(e) = start_wpa(Some(&creds)) {
                return err(&e);
            }
            let j = status_json();
            st.set("wifi", &j);
            format!("{{\"ok\":true,\"value\":{j}}}")
        }
        ("disconnect", None) => {
            let _guard = LOCK.lock().unwrap();
            stop_wifi();
            let j = status_json();
            st.set("wifi", &j);
            format!("{{\"ok\":true,\"value\":{j}}}")
        }
        ("forget", None) => {
            let _guard = LOCK.lock().unwrap();
            stop_wifi();
            let _ = clear_creds();
            let j = status_json();
            st.set("wifi", &j);
            format!("{{\"ok\":true,\"value\":{j}}}")
        }
        _ => err("usage: wifi status | scan | connect <ssid> [psk] | connect json {\"ssid\":...,\"psk\":...} | disconnect | forget"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_parser_dedups_sorts_and_filters_hidden() {
        let sample = "\
bssid / frequency / signal level / flags / ssid
94:54:c5:f1:97:71\t2412\t-38\t[WPA2-PSK-CCMP][ESS]\tOpeNaka-Sniffer
de:b3:70:b7:4e:30\t2437\t-65\t[WPA2-PSK-CCMP][ESS]\t
ea:b3:70:b7:4e:30\t2437\t-65\t[WPA2-PSK-CCMP][ESS]\tSologne_IoT
d8:b3:70:b7:4e:30\t2437\t-72\t[WPA2-PSK-CCMP][ESS]\tSologne
d8:b3:70:b7:4e:31\t5180\t-58\t[WPA2-PSK-CCMP][ESS]\tSologne
aa:bb:cc:dd:ee:ff\t2462\t-80\t[ESS]\tCafe\\xc3\\xa9 Libre
";
        let nets = parse_scan_results(sample);
        assert_eq!(nets.len(), 4);
        assert_eq!(nets[0].ssid, "OpeNaka-Sniffer");
        assert_eq!(nets[0].rssi, -38);
        assert!(nets[0].secure);
        assert_eq!(nets[1].ssid, "Sologne");
        assert_eq!(nets[1].rssi, -58);
        assert_eq!(nets[1].freq, 5180);
        assert_eq!(nets[2].ssid, "Sologne_IoT");
        assert_eq!(nets[3].ssid, "Cafeé Libre");
        assert!(!nets[3].secure);
    }

    #[test]
    fn connect_arg_parses_cli_and_json_with_spaces() {
        let c1 = parse_connect_arg("Sologne secretpass123").unwrap();
        assert_eq!(c1.ssid, "Sologne");
        assert_eq!(c1.psk, "secretpass123");

        let c2 = parse_connect_arg("OpenGuest").unwrap();
        assert_eq!(c2.ssid, "OpenGuest");
        assert_eq!(c2.psk, "");

        let c3 = parse_connect_arg(r#"json {"ssid":"Salle des Fêtes","psk":"pa\"ss\\1234"}"#).unwrap();
        assert_eq!(c3.ssid, "Salle des Fêtes");
        assert_eq!(c3.psk, "pa\"ss\\1234");
    }

    #[test]
    fn validate_rejects_short_psk_and_control_chars() {
        assert!(validate_creds("", "12345678").is_err());
        assert!(validate_creds("MyWifi", "short").is_err());
        assert!(validate_creds("Bad\nWifi", "12345678").is_err());
        assert!(validate_creds("MyWifi", "bad\npass123").is_err());
    }

    #[test]
    fn wpa_conf_and_saved_roundtrip() {
        let c = validate_creds("My \"Home\"", "p@ss\\word!").unwrap();
        let conf = render_wpa_conf(Some(&c));
        assert!(conf.contains("ssid=\"My \\\"Home\\\"\""));
        assert!(conf.contains("psk=\"p@ss\\\\word!\""));

        let saved = encode_saved(&c);
        assert_eq!(decode_saved(&saved), Some(c));

        let open = validate_creds("FreeWifi", "").unwrap();
        let open_conf = render_wpa_conf(Some(&open));
        assert!(open_conf.contains("key_mgmt=NONE"));
    }
}
