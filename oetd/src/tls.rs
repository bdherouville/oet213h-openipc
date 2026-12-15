// In-process rustls HTTPS admin terminator (:443), optional :80 -> :443 redirect,
// self-signed ECDSA P-256 certificate lifecycle in oet-data/oetd/tls/, and same-origin
// authenticated `/apps/<name>/local/<rest>` reverse-proxy to loopback app ports.
use crate::{
    api::{base64, err, esc, unbase64},
    data, ffi,
};
use ring::{
    digest::{digest, SHA256},
    rand::{SecureRandom, SystemRandom},
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use rustls::{ServerConfig, ServerConnection};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer};
use std::{
    collections::VecDeque,
    io::{self, ErrorKind, Read, Write},
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    os::unix::io::AsRawFd,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, RwLock,
    },
    thread,
    time::Duration,
};

pub const HTTPD_ADDR: &str = "127.0.0.1:8088";
const HTTPS_PORT: u16 = 443;
const HTTP_PORT: u16 = 80;
const MAX_CONNS: usize = 8;
const MAX_HEADER_BYTES: usize = 16 << 10;
const CERT_FILE: &str = "tls/cert.pem";
const KEY_FILE: &str = "tls/key.pem";
const CUSTOM_FILE: &str = "tls/custom";
const MODE_FILE: &str = "tls/mode";

const NOT_BEFORE_UTC: &str = "250101000000Z";
const NOT_AFTER_UTC: &str = "351231235959Z";

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;
const POLLOUT: i16 = 0x0004;

extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

#[derive(Clone, Debug, PartialEq)]
pub struct CertInfo {
    pub custom: bool,
    pub sha256: String,
    pub sans: Vec<String>,
    pub not_before: String,
    pub not_after: String,
}

#[derive(Clone)]
struct LoadedTls {
    config: Arc<ServerConfig>,
    info: CertInfo,
}

static STATE: RwLock<Option<LoadedTls>> = RwLock::new(None);
static MODE: Mutex<String> = Mutex::new(String::new());
static RUNNING: AtomicBool = AtomicBool::new(false);
static TLS_GEN: AtomicU64 = AtomicU64::new(0);
static HTTP_GEN: AtomicU64 = AtomicU64::new(0);
static ACTIVE_CONNS: AtomicUsize = AtomicUsize::new(0);

// --- ASN.1 DER builder for self-signed ECDSA P-256 X.509 v3 ---

fn der_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        vec![len as u8]
    } else if len <= 0xff {
        vec![0x81, len as u8]
    } else if len <= 0xffff {
        vec![0x82, (len >> 8) as u8, len as u8]
    } else {
        vec![0x83, (len >> 16) as u8, (len >> 8) as u8, len as u8]
    }
}

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 4 + body.len());
    out.push(tag);
    out.extend_from_slice(&der_len(body.len()));
    out.extend_from_slice(body);
    out
}

fn der_seq(parts: &[&[u8]]) -> Vec<u8> {
    let mut body = Vec::new();
    for p in parts {
        body.extend_from_slice(p);
    }
    der_tlv(0x30, &body)
}

fn der_set(body: &[u8]) -> Vec<u8> {
    der_tlv(0x31, body)
}

fn der_oid(oid: &[u8]) -> Vec<u8> {
    der_tlv(0x06, oid)
}

fn der_int(bytes: &[u8]) -> Vec<u8> {
    let mut s = bytes;
    while s.len() > 1 && s[0] == 0 {
        s = &s[1..];
    }
    let mut body = Vec::with_capacity(s.len() + 1);
    if s.is_empty() {
        body.push(0);
    } else {
        if s[0] & 0x80 != 0 {
            body.push(0);
        }
        body.extend_from_slice(s);
    }
    der_tlv(0x02, &body)
}

fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(1 + bytes.len());
    body.push(0); // 0 unused bits
    body.extend_from_slice(bytes);
    der_tlv(0x03, &body)
}

fn der_octet(bytes: &[u8]) -> Vec<u8> {
    der_tlv(0x04, bytes)
}

fn der_utf8(s: &str) -> Vec<u8> {
    der_tlv(0x0c, s.as_bytes())
}

fn der_utc_time(s: &str) -> Vec<u8> {
    der_tlv(0x17, s.as_bytes())
}

fn der_explicit(tag_num: u8, body: &[u8]) -> Vec<u8> {
    der_tlv(0xa0 | tag_num, body)
}

fn der_bool_true() -> [u8; 3] {
    [0x01, 0x01, 0xff]
}

fn der_ext(oid: &[u8], critical: bool, value: &[u8]) -> Vec<u8> {
    let oid_tlv = der_oid(oid);
    let val_tlv = der_octet(value);
    if critical {
        let crit = der_bool_true();
        der_seq(&[&oid_tlv, &crit, &val_tlv])
    } else {
        der_seq(&[&oid_tlv, &val_tlv])
    }
}

fn pem_encode(label: &str, der: &[u8]) -> String {
    let b64 = base64(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

fn pem_decode_blocks(input: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Ok(text) = std::str::from_utf8(input) else { return vec![] };
    let mut blocks = vec![];
    let mut current_label: Option<String> = None;
    let mut b64 = String::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("-----BEGIN ").and_then(|s| s.strip_suffix("-----")) {
            current_label = Some(rest.to_string());
            b64.clear();
        } else if l.starts_with("-----END ") && l.ends_with("-----") {
            if let Some(label) = current_label.take() {
                if let Some(der) = unbase64(&b64) {
                    blocks.push((label, der));
                }
            }
            b64.clear();
        } else if current_label.is_some() {
            b64.push_str(l);
        }
    }
    blocks
}

pub fn sha256_hex(der: &[u8]) -> String {
    let d = digest(&SHA256, der);
    let mut s = String::with_capacity(64);
    for b in d.as_ref() {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Generates a self-signed ECDSA P-256 certificate (DER + PKCS#8 key DER) with SANs:
/// optional `eth0` IPv4, `oet213h.local`, `localhost`, `127.0.0.1`, valid 2025-01-01..2035-12-31.
pub fn generate_self_signed(eth0_ip: Option<Ipv4Addr>) -> Result<(Vec<u8>, Vec<u8>), String> {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
        .map_err(|_| "ecdsa keygen failed".to_string())?;
    let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
        .map_err(|_| "ecdsa pkcs8 parse failed".to_string())?;

    let mut serial = [0u8; 8];
    rng.fill(&mut serial).map_err(|_| "rng failed".to_string())?;
    serial[0] &= 0x7f;
    if serial.iter().all(|&b| b == 0) {
        serial[7] = 1;
    }

    // ecdsa-with-SHA256: 1.2.840.10045.4.3.2 (no parameters per RFC 5758)
    let sig_alg = der_seq(&[&der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);

    // CN = oet213h.local
    let cn_atv = der_seq(&[&der_oid(&[0x55, 0x04, 0x03]), &der_utf8("oet213h.local")]);
    let name = der_seq(&[&der_set(&cn_atv)]);

    // Validity: 2025-01-01T00:00:00Z to 2035-12-31T23:59:59Z
    let validity = der_seq(&[&der_utc_time(NOT_BEFORE_UTC), &der_utc_time(NOT_AFTER_UTC)]);

    // SubjectPublicKeyInfo: id-ecPublicKey (1.2.840.10045.2.1), prime256v1 (1.2.840.10045.3.1.7)
    let spki_alg = der_seq(&[
        &der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]),
        &der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]),
    ]);
    let spki = der_seq(&[&spki_alg, &der_bit_string(kp.public_key().as_ref())]);

    // Extensions: BasicConstraints, KeyUsage, ExtKeyUsage, SubjectAltName
    let ext_bc = der_ext(&[0x55, 0x1d, 0x13], true, &der_seq(&[]));
    // KeyUsage: digitalSignature (bit 0 -> 0x80, 7 unused bits)
    let ku_bits = [0x03, 0x02, 0x07, 0x80];
    let ext_ku = der_ext(&[0x55, 0x1d, 0x0f], true, &ku_bits);
    // ExtKeyUsage: id-kp-serverAuth (1.3.6.1.5.5.7.3.1)
    let eku_seq = der_seq(&[&der_oid(&[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01])]);
    let ext_eku = der_ext(&[0x55, 0x1d, 0x25], false, &eku_seq);

    let mut san_items: Vec<Vec<u8>> = Vec::new();
    if let Some(ip) = eth0_ip {
        if ip != Ipv4Addr::LOCALHOST {
            san_items.push(der_tlv(0x87, &ip.octets()));
        }
    }
    san_items.push(der_tlv(0x82, b"oet213h.local"));
    san_items.push(der_tlv(0x82, b"localhost"));
    san_items.push(der_tlv(0x87, &Ipv4Addr::LOCALHOST.octets()));
    let san_refs: Vec<&[u8]> = san_items.iter().map(Vec::as_slice).collect();
    let ext_san = der_ext(&[0x55, 0x1d, 0x11], false, &der_seq(&san_refs));

    let exts = der_explicit(3, &der_seq(&[&ext_bc, &ext_ku, &ext_eku, &ext_san]));
    let version = der_explicit(0, &der_int(&[2]));
    let serial_tlv = der_int(&serial);

    let tbs = der_seq(&[&version, &serial_tlv, &sig_alg, &name, &validity, &name, &spki, &exts]);
    let sig = kp.sign(&rng, &tbs).map_err(|_| "ecdsa sign failed".to_string())?;
    let cert_der = der_seq(&[&tbs, &sig_alg, &der_bit_string(sig.as_ref())]);
    Ok((cert_der, pkcs8.as_ref().to_vec()))
}

// --- Minimal DER reader to inspect Validity & SANs of any X.509 certificate ---

fn read_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let &tag = input.first()?;
    let &b1 = input.get(1)?;
    let (len, hdr) = if b1 < 0x80 {
        (b1 as usize, 2)
    } else {
        let n = (b1 & 0x7f) as usize;
        if n == 0 || n > 4 || input.len() < 2 + n {
            return None;
        }
        let mut len = 0usize;
        for &b in &input[2..2 + n] {
            len = (len << 8) | b as usize;
        }
        (len, 2 + n)
    };
    if input.len() < hdr + len {
        return None;
    }
    Some((tag, &input[hdr..hdr + len], &input[hdr + len..]))
}

fn format_x509_time(tag: u8, bytes: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(bytes).ok()?;
    match tag {
        // UTCTime: YYMMDDHHMMSSZ
        0x17 if s.len() >= 6 => {
            let yy: u16 = s[0..2].parse().ok()?;
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            Some(format!("{year:04}-{}-{}", &s[2..4], &s[4..6]))
        }
        // GeneralizedTime: YYYYMMDDHHMMSSZ
        0x18 if s.len() >= 8 => Some(format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8])),
        _ => None,
    }
}

fn inspect_cert(der: &[u8], custom: bool) -> CertInfo {
    let sha256 = sha256_hex(der);
    let mut sans = Vec::new();
    let mut not_before = String::new();
    let mut not_after = String::new();

    if let Some((0x30, cert_body, _)) = read_tlv(der) {
        if let Some((0x30, mut tbs, _)) = read_tlv(cert_body) {
            // Optional [0] version
            if let Some((0xa0, _, rest)) = read_tlv(tbs) {
                tbs = rest;
            }
            // serialNumber, signature, issuer
            for _ in 0..3 {
                if let Some((_, _, rest)) = read_tlv(tbs) {
                    tbs = rest;
                } else {
                    tbs = &[];
                }
            }
            // validity
            if let Some((0x30, val, rest)) = read_tlv(tbs) {
                if let Some((t1, b1, vrest)) = read_tlv(val) {
                    if let Some(d) = format_x509_time(t1, b1) {
                        not_before = d;
                    }
                    if let Some((t2, b2, _)) = read_tlv(vrest) {
                        if let Some(d) = format_x509_time(t2, b2) {
                            not_after = d;
                        }
                    }
                }
                tbs = rest;
            }
            // subject, spki, then optional tags until [3] extensions
            while let Some((tag, body, rest)) = read_tlv(tbs) {
                tbs = rest;
                if tag == 0xa3 {
                    if let Some((0x30, mut exts, _)) = read_tlv(body) {
                        while let Some((0x30, mut ext, erest)) = read_tlv(exts) {
                            exts = erest;
                            if let Some((0x06, oid, mut frest)) = read_tlv(ext) {
                                if oid == [0x55, 0x1d, 0x11] {
                                    // Skip optional critical BOOLEAN
                                    if let Some((0x01, _, after_crit)) = read_tlv(frest) {
                                        frest = after_crit;
                                    }
                                    if let Some((0x04, oct, _)) = read_tlv(frest) {
                                        if let Some((0x30, mut gn, _)) = read_tlv(oct) {
                                            while let Some((gtag, gval, grest)) = read_tlv(gn) {
                                                gn = grest;
                                                match gtag {
                                                    0x82 => {
                                                        if let Ok(s) = std::str::from_utf8(gval) {
                                                            sans.push(s.to_string());
                                                        }
                                                    }
                                                    0x87 if gval.len() == 4 => {
                                                        sans.push(Ipv4Addr::new(gval[0], gval[1], gval[2], gval[3]).to_string());
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            let _ = &mut ext;
                        }
                    }
                }
            }
        }
    }

    CertInfo { custom, sha256, sans, not_before, not_after }
}

// --- Parsing & validating cert/key with rustls ---

fn parse_certs(raw: &[u8]) -> Result<Vec<CertificateDer<'static>>, String> {
    let blocks = pem_decode_blocks(raw);
    if !blocks.is_empty() {
        let certs: Vec<CertificateDer<'static>> = blocks
            .into_iter()
            .filter(|(label, _)| label == "CERTIFICATE")
            .map(|(_, der)| CertificateDer::from(der))
            .collect();
        if certs.is_empty() {
            return Err("no CERTIFICATE block in PEM".into());
        }
        return Ok(certs);
    }
    if raw.first() == Some(&0x30) && raw.len() > 16 {
        return Ok(vec![CertificateDer::from(raw.to_vec())]);
    }
    Err("certificate must be PEM or DER".into())
}

fn parse_key(raw: &[u8]) -> Result<PrivateKeyDer<'static>, String> {
    let blocks = pem_decode_blocks(raw);
    if !blocks.is_empty() {
        for (label, der) in blocks {
            match label.as_str() {
                "PRIVATE KEY" => return Ok(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der))),
                "EC PRIVATE KEY" => return Ok(PrivateKeyDer::Sec1(PrivateSec1KeyDer::from(der))),
                "RSA PRIVATE KEY" => return Ok(PrivateKeyDer::Pkcs1(PrivatePkcs1KeyDer::from(der))),
                _ => {}
            }
        }
        return Err("no PRIVATE KEY / EC PRIVATE KEY / RSA PRIVATE KEY block in PEM".into());
    }
    if raw.first() == Some(&0x30) && raw.len() > 16 {
        return Ok(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(raw.to_vec())));
    }
    Err("private key must be PEM or DER".into())
}

fn build_server_config(cert_raw: &[u8], key_raw: &[u8], custom: bool) -> Result<(LoadedTls, String, String), String> {
    let certs = parse_certs(cert_raw)?;
    let key = parse_key(key_raw)?;
    let leaf_der = certs[0].as_ref().to_vec();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("tls protocol config: {e}"))?
        .with_no_client_auth()
        .with_single_cert(certs.clone(), key.clone_key())
        .map_err(|e| format!("invalid cert/key: {e}"))?;

    // Canonical PEM text for persistence
    let cert_pem = if std::str::from_utf8(cert_raw).is_ok_and(|s| s.contains("-----BEGIN CERTIFICATE-----")) {
        String::from_utf8(cert_raw.to_vec()).unwrap()
    } else {
        certs.iter().map(|c| pem_encode("CERTIFICATE", c.as_ref())).collect()
    };
    let key_pem = if std::str::from_utf8(key_raw).is_ok_and(|s| s.contains("-----BEGIN ")) {
        String::from_utf8(key_raw.to_vec()).unwrap()
    } else {
        pem_encode("PRIVATE KEY", key.secret_der())
    };

    let info = inspect_cert(&leaf_der, custom);
    Ok((LoadedTls { config: Arc::new(config), info }, cert_pem, key_pem))
}

fn current_eth0_ipv4() -> Option<Ipv4Addr> {
    let ip = ffi::ipv4("eth0")?;
    ip.split('/').next()?.parse().ok()
}

fn load_or_generate() -> Result<LoadedTls, String> {
    // 1. Try loading persisted cert & key from oet-data/oetd/tls/
    if let (Some(cert_pem), Some(key_pem)) = (data::read(CERT_FILE), data::read(KEY_FILE)) {
        let custom = data::read(CUSTOM_FILE).is_some();
        if let Ok((loaded, _, _)) = build_server_config(cert_pem.as_bytes(), key_pem.as_bytes(), custom) {
            return Ok(loaded);
        }
        println!("OETD tls: persisted cert/key invalid, regenerating");
    }
    // 2. Generate self-signed ECDSA P-256 cert
    let (cert_der, key_der) = generate_self_signed(current_eth0_ipv4())?;
    let cert_pem = pem_encode("CERTIFICATE", &cert_der);
    let key_pem = pem_encode("PRIVATE KEY", &key_der);
    let (loaded, _, _) = build_server_config(cert_pem.as_bytes(), key_pem.as_bytes(), false)?;
    // Persist best-effort; if oet-data is read-only/blocked, continue with ephemeral in-memory cert
    if data::blocked().is_none() {
        let _ = data::with_rw(|d| {
            data::save_in(d, CERT_FILE, cert_pem.as_bytes(), false, 0o644)?;
            data::save_in(d, KEY_FILE, key_pem.as_bytes(), false, 0o600)
        });
    }
    Ok(loaded)
}

fn ensure_loaded() -> Result<LoadedTls, String> {
    if let Some(loaded) = STATE.read().unwrap().clone() {
        return Ok(loaded);
    }
    let loaded = load_or_generate()?;
    *STATE.write().unwrap() = Some(loaded.clone());
    Ok(loaded)
}

fn current_mode() -> String {
    let mut m = MODE.lock().unwrap();
    if m.is_empty() {
        *m = match data::read(MODE_FILE).as_deref().map(str::trim) {
            Some("only") => "only".into(),
            _ => "redirect".into(),
        };
    }
    m.clone()
}

// --- RFC1918 + loopback ACL ---

pub fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return true;
            }
            let o = v4.octets();
            o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168)
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_lan_ip(IpAddr::V4(v4));
            }
            false
        }
    }
}

// --- Connection cap RAII guard ---

struct ConnGuard;

impl ConnGuard {
    fn acquire() -> Option<Self> {
        let mut cur = ACTIVE_CONNS.load(Ordering::SeqCst);
        loop {
            if cur >= MAX_CONNS {
                return None;
            }
            match ACTIVE_CONNS.compare_exchange_weak(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(ConnGuard),
                Err(next) => cur = next,
            }
        }
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        ACTIVE_CONNS.fetch_sub(1, Ordering::SeqCst);
    }
}

// --- HTTP header parsing, Basic Auth check, and `/apps/<name>/local/` routing ---

/// Matches `/apps/<name>/local`, `/apps/<name>/local/<rest>`, or `/apps/<name>/local?<query>`.
/// Returns `(name, rewritten_target)` where `rewritten_target` starts with `/`.
fn parse_local_route(target: &str) -> Option<(&str, String)> {
    let rest = target.strip_prefix("/apps/")?;
    let (name, after_name) = rest.split_once('/')?;
    if !crate::layout::name_ok(name) {
        return None;
    }
    if after_name == "local" {
        Some((name, "/".into()))
    } else if let Some(sub) = after_name.strip_prefix("local/") {
        Some((name, format!("/{sub}")))
    } else if let Some(q) = after_name.strip_prefix("local?") {
        Some((name, format!("/?{q}")))
    } else {
        None
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn read_http_head<R: Read>(r: &mut R) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    loop {
        if let Some(end) = find_header_end(&buf) {
            let extra = buf.split_off(end);
            return Ok((buf, extra));
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return Err(io::Error::new(ErrorKind::InvalidData, "HTTP headers too large"));
        }
        let n = r.read(&mut tmp)?;
        if n == 0 {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "EOF before headers complete"));
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn header_value<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    for line in headers.split("\r\n").skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case(name) {
                return Some(v.trim());
            }
        }
    }
    None
}

/// Verifies Basic Auth by sending a `HEAD /` probe to the loopback BusyBox `httpd` backend.
/// Fails closed if `Authorization` is missing, backend is unreachable, or backend returns 401/403.
fn verify_auth_via_httpd(httpd_addr: SocketAddr, auth_header: &str) -> bool {
    if auth_header.contains('\r') || auth_header.contains('\n') {
        return false;
    }
    let Ok(mut s) = TcpStream::connect_timeout(&httpd_addr, Duration::from_secs(3)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(3)));
    let req = format!("HEAD / HTTP/1.0\r\nAuthorization: {auth_header}\r\nConnection: close\r\n\r\n");
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = [0u8; 64];
    let Ok(n) = s.read(&mut resp) else { return false };
    let Ok(line) = std::str::from_utf8(&resp[..n]) else { return false };
    let first = line.lines().next().unwrap_or("");
    let code = first.split_whitespace().nth(1).unwrap_or("");
    !code.is_empty() && code != "401" && code != "403"
}

fn rewrite_local_request(head_str: &str, new_target: &str) -> Option<Vec<u8>> {
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?;
    let _old_target = parts.next()?;
    let version = parts.next().unwrap_or("HTTP/1.1");

    let mut out = format!("{method} {new_target} {version}\r\n");
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, _)) = line.split_once(':') {
            let kt = k.trim();
            if kt.eq_ignore_ascii_case("authorization") || kt.eq_ignore_ascii_case("connection") {
                continue;
            }
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    Some(out.into_bytes())
}

// --- Bidirectional non-blocking poll() splice between TLS client and upstream TCP ---

fn splice_tls(
    tls: &mut ServerConnection,
    client: &mut TcpStream,
    upstream: &mut TcpStream,
    initial_to_upstream: Vec<u8>,
) {
    let _ = client.set_nonblocking(true);
    let _ = upstream.set_nonblocking(true);

    let mut to_upstream: VecDeque<u8> = initial_to_upstream.into();
    let mut client_eof = false;
    let mut upstream_eof = false;
    let mut upstream_shut_write = false;
    let mut buf = [0u8; 16384];

    loop {
        // 1. Drain any decrypted plaintext already buffered in rustls
        while !client_eof && to_upstream.len() < 65536 {
            match tls.reader().read(&mut buf) {
                Ok(0) => {
                    client_eof = true;
                    break;
                }
                Ok(n) => to_upstream.extend(&buf[..n]),
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return,
            }
        }

        // 2. Flush any pending TLS output to client
        while tls.wants_write() {
            match tls.write_tls(client) {
                Ok(0) => return,
                Ok(_) => {}
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return,
            }
        }

        // 3. Flush buffered plaintext to upstream
        while !to_upstream.is_empty() {
            let (front, _) = to_upstream.as_slices();
            match upstream.write(front) {
                Ok(0) => return,
                Ok(n) => {
                    to_upstream.drain(..n);
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return,
            }
        }

        // 4. Half-close upstream once client finishes sending
        if client_eof && to_upstream.is_empty() && !upstream_shut_write {
            let _ = upstream.shutdown(Shutdown::Write);
            upstream_shut_write = true;
        }

        // 5. Close TLS cleanly once upstream finishes sending and TLS output is drained
        if upstream_eof && !tls.wants_write() {
            tls.send_close_notify();
            for _ in 0..4 {
                if !tls.wants_write() {
                    break;
                }
                match tls.write_tls(client) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return;
        }

        // 6. Wait for readability/writability with 30 s idle timeout
        let mut fds = [
            PollFd {
                fd: client.as_raw_fd(),
                events: if !client_eof && to_upstream.len() < 65536 { POLLIN } else { 0 }
                    | if tls.wants_write() { POLLOUT } else { 0 },
                revents: 0,
            },
            PollFd {
                fd: upstream.as_raw_fd(),
                events: if !upstream_eof && !tls.wants_write() { POLLIN } else { 0 }
                    | if !to_upstream.is_empty() { POLLOUT } else { 0 },
                revents: 0,
            },
        ];

        let rc = unsafe { poll(fds.as_mut_ptr(), fds.len(), 30_000) };
        if rc <= 0 {
            return;
        }

        // 7. Read encrypted bytes from client
        if fds[0].revents & POLLIN != 0 {
            match tls.read_tls(client) {
                Ok(0) => client_eof = true,
                Ok(_) => {
                    if tls.process_new_packets().is_err() {
                        return;
                    }
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }

        // 8. Read response bytes from upstream and feed into TLS writer
        if fds[1].revents & POLLIN != 0 {
            match upstream.read(&mut buf) {
                Ok(0) => upstream_eof = true,
                Ok(n) => {
                    if tls.writer().write_all(&buf[..n]).is_err() {
                        return;
                    }
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }
    }
}

fn send_tls_response(tls: &mut ServerConnection, client: &mut TcpStream, resp: &[u8]) {
    let mut stream = rustls::Stream::new(tls, client);
    let _ = stream.write_all(resp);
    let _ = stream.flush();
    stream.conn.send_close_notify();
    let _ = stream.conn.write_tls(stream.sock);
}

fn handle_tls_client(
    mut client: TcpStream,
    cfg: Arc<ServerConfig>,
    httpd_addr: SocketAddr,
    lookup_port: fn(&str) -> Option<u16>,
) {
    let _guard = match ConnGuard::acquire() {
        Some(g) => g,
        None => return,
    };
    let _ = client.set_nonblocking(false);
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(10)));

    let Ok(mut tls) = ServerConnection::new(cfg) else { return };

    // Read initial HTTP request headers over TLS (handshake happens automatically on first read)
    let (head_buf, extra) = {
        let mut stream = rustls::Stream::new(&mut tls, &mut client);
        match read_http_head(&mut stream) {
            Ok(v) => v,
            Err(_) => return,
        }
    };

    let head_str = String::from_utf8_lossy(&head_buf);
    let target = head_str.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");

    // Route `/apps/<name>/local/...` to app's loopback port if declared in app.conf
    if let Some((app_name, rewritten_target)) = parse_local_route(target) {
        if let Some(port) = lookup_port(app_name) {
            let authorized = header_value(&head_str, "authorization")
                .is_some_and(|auth| verify_auth_via_httpd(httpd_addr, auth));
            if !authorized {
                send_tls_response(
                    &mut tls,
                    &mut client,
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"oetd\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                return;
            }
            let Some(mut rewritten) = rewrite_local_request(&head_str, &rewritten_target) else {
                send_tls_response(&mut tls, &mut client, b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            };
            rewritten.extend_from_slice(&extra);
            let app_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            let Ok(mut upstream) = TcpStream::connect_timeout(&app_addr, Duration::from_secs(5)) else {
                send_tls_response(&mut tls, &mut client, b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            };
            splice_tls(&mut tls, &mut client, &mut upstream, rewritten);
            return;
        }
    }

    // Default: splice directly to loopback BusyBox httpd
    let Ok(mut upstream) = TcpStream::connect_timeout(&httpd_addr, Duration::from_secs(5)) else {
        send_tls_response(&mut tls, &mut client, b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let mut initial = head_buf;
    initial.extend_from_slice(&extra);
    splice_tls(&mut tls, &mut client, &mut upstream, initial);
}

// --- Port 80 -> HTTPS 301 redirect ---

fn handle_http_redirect(mut client: TcpStream) {
    let _ = client.set_nonblocking(false);
    let _ = client.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok((head_buf, _)) = read_http_head(&mut client) else { return };
    let head_str = String::from_utf8_lossy(&head_buf);
    let path = head_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .filter(|p| p.starts_with('/') && !p.contains('\r') && !p.contains('\n'))
        .unwrap_or("/");
    let host_hdr = header_value(&head_str, "host")
        .map(|h| h.strip_suffix(":80").unwrap_or(h))
        .filter(|h| !h.is_empty() && !h.contains('\r') && !h.contains('\n') && !h.contains('/'));
    let fallback_host;
    let host = match host_hdr {
        Some(h) => h,
        None => {
            fallback_host = current_eth0_ipv4().map_or_else(|| "localhost".into(), |ip| ip.to_string());
            &fallback_host
        }
    };
    let resp = format!(
        "HTTP/1.1 301 Moved Permanently\r\nLocation: https://{host}{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let _ = client.write_all(resp.as_bytes());
}

fn spawn_redirect_listener(listener: TcpListener, gen: u64) {
    let _ = listener.set_nonblocking(true);
    thread::spawn(move || loop {
        if HTTP_GEN.load(Ordering::SeqCst) != gen {
            break;
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                if !is_lan_ip(peer.ip()) {
                    drop(stream);
                    continue;
                }
                thread::spawn(move || handle_http_redirect(stream));
            }
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

fn start_redirect() {
    let gen = HTTP_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    match TcpListener::bind(("0.0.0.0", HTTP_PORT)) {
        Ok(l) => spawn_redirect_listener(l, gen),
        Err(e) => println!("OETD tls: bind :{HTTP_PORT} redirect failed: {e}"),
    }
}

fn stop_redirect() {
    HTTP_GEN.fetch_add(1, Ordering::SeqCst);
}

fn spawn_tls_listener(
    listener: TcpListener,
    gen: u64,
    httpd_addr: SocketAddr,
    lookup_port: fn(&str) -> Option<u16>,
    config_src: fn() -> Option<Arc<ServerConfig>>,
) {
    let _ = listener.set_nonblocking(true);
    thread::spawn(move || loop {
        if TLS_GEN.load(Ordering::SeqCst) != gen {
            break;
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                if !is_lan_ip(peer.ip()) {
                    drop(stream);
                    continue;
                }
                let Some(cfg) = config_src() else {
                    drop(stream);
                    continue;
                };
                thread::spawn(move || handle_tls_client(stream, cfg, httpd_addr, lookup_port));
            }
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

fn active_config() -> Option<Arc<ServerConfig>> {
    STATE.read().unwrap().as_ref().map(|s| s.config.clone())
}

/// Starts the HTTPS terminator on `:443` and (when mode == `redirect`) the `:80` redirect listener.
pub fn start() -> Result<(), String> {
    let _ = ensure_loaded()?;
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let listener = match TcpListener::bind(("0.0.0.0", HTTPS_PORT)) {
        Ok(l) => l,
        Err(e) => {
            RUNNING.store(false, Ordering::SeqCst);
            return Err(format!("bind :{HTTPS_PORT}: {e}"));
        }
    };
    let gen = TLS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let httpd_addr: SocketAddr = HTTPD_ADDR.parse().unwrap();
    spawn_tls_listener(listener, gen, httpd_addr, crate::apps::local_port, active_config);
    if current_mode() == "redirect" {
        start_redirect();
    }
    Ok(())
}

/// Stops both `:443` and `:80` listeners.
pub fn stop() {
    RUNNING.store(false, Ordering::SeqCst);
    TLS_GEN.fetch_add(1, Ordering::SeqCst);
    stop_redirect();
}

// --- Socket API: `editor tls get | set <cert-b64> <key-b64> | reset | mode redirect|only` ---

fn info_json(info: &CertInfo) -> String {
    let sans: Vec<String> = info.sans.iter().map(|s| esc(s)).collect();
    format!(
        "{{\"ok\":true,\"enabled\":{},\"mode\":{},\"custom\":{},\"sha256\":{},\"sans\":[{}],\"not_before\":{},\"not_after\":{}}}",
        RUNNING.load(Ordering::SeqCst),
        esc(&current_mode()),
        info.custom,
        esc(&info.sha256),
        sans.join(","),
        esc(&info.not_before),
        esc(&info.not_after),
    )
}

pub fn request(arg: Option<&str>) -> String {
    let mut parts = arg.unwrap_or("").split_whitespace();
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("get"), None, _, _) => match ensure_loaded() {
            Ok(loaded) => info_json(&loaded.info),
            Err(e) => err(&e),
        },
        (Some("set"), Some(cert_b64), Some(key_b64), None) => {
            let Some(cert_raw) = unbase64(cert_b64) else {
                return err("cert: not valid base64");
            };
            let Some(key_raw) = unbase64(key_b64) else {
                return err("key: not valid base64");
            };
            let (loaded, cert_pem, key_pem) = match build_server_config(&cert_raw, &key_raw, true) {
                Ok(v) => v,
                Err(e) => return err(&e),
            };
            if let Err(e) = data::with_rw(|d| {
                data::save_in(d, CERT_FILE, cert_pem.as_bytes(), false, 0o644)?;
                data::save_in(d, KEY_FILE, key_pem.as_bytes(), false, 0o600)?;
                data::save_in(d, CUSTOM_FILE, b"1\n", false, 0o644)
            }) {
                return err(&e);
            }
            *STATE.write().unwrap() = Some(loaded);
            "{\"ok\":true}".into()
        }
        (Some("reset"), None, _, _) => {
            let (cert_der, key_der) = match generate_self_signed(current_eth0_ipv4()) {
                Ok(v) => v,
                Err(e) => return err(&e),
            };
            let cert_pem = pem_encode("CERTIFICATE", &cert_der);
            let key_pem = pem_encode("PRIVATE KEY", &key_der);
            let (loaded, _, _) = match build_server_config(cert_pem.as_bytes(), key_pem.as_bytes(), false) {
                Ok(v) => v,
                Err(e) => return err(&e),
            };
            if data::blocked().is_none() {
                let _ = data::with_rw(|d| {
                    let _ = std::fs::remove_file(format!("{d}/{CUSTOM_FILE}"));
                    data::save_in(d, CERT_FILE, cert_pem.as_bytes(), false, 0o644)?;
                    data::save_in(d, KEY_FILE, key_pem.as_bytes(), false, 0o600)
                });
            }
            *STATE.write().unwrap() = Some(loaded);
            "{\"ok\":true}".into()
        }
        (Some("mode"), Some(m @ ("redirect" | "only")), None, _) => {
            if let Err(e) = data::with_rw(|d| data::save_in(d, MODE_FILE, format!("{m}\n").as_bytes(), false, 0o644)) {
                return err(&e);
            }
            *MODE.lock().unwrap() = m.to_string();
            if RUNNING.load(Ordering::SeqCst) {
                if m == "redirect" {
                    start_redirect();
                } else {
                    stop_redirect();
                }
            }
            "{\"ok\":true}".into()
        }
        _ => err("usage: editor tls get | set <cert-b64> <key-b64> | reset | mode redirect|only"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};
    use rustls_pki_types::{ServerName, UnixTime};
    use std::net::Ipv6Addr;

    /// Test-only verifier that captures the peer's leaf DER cert so we can verify it matches.
    #[derive(Debug)]
    struct CaptureVerifier(Arc<Mutex<Option<Vec<u8>>>>);

    impl ServerCertVerifier for CaptureVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            *self.0.lock().unwrap() = Some(end_entity.as_ref().to_vec());
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![
                SignatureScheme::ECDSA_NISTP256_SHA256,
                SignatureScheme::ECDSA_NISTP384_SHA384,
                SignatureScheme::RSA_PSS_SHA256,
                SignatureScheme::RSA_PKCS1_SHA256,
            ]
        }
    }

    fn tls_get(addr: SocketAddr, req: &str) -> (Vec<u8>, String) {
        let seen = Arc::new(Mutex::new(None));
        let client_cfg = Arc::new(
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(CaptureVerifier(seen.clone())))
                .with_no_client_auth(),
        );
        let mut conn = ClientConnection::new(client_cfg, ServerName::try_from("localhost").unwrap()).unwrap();
        let mut tcp = TcpStream::connect(addr).unwrap();
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(5)));
        let mut stream = rustls::Stream::new(&mut conn, &mut tcp);
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        let der = seen.lock().unwrap().clone().unwrap();
        (der, resp)
    }

    #[test]
    fn rfc1918_acl() {
        for ip in [
            IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(10, 255, 255, 254)),
            IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(172, 31, 255, 254)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 99)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6("::ffff:192.168.1.5".parse().unwrap()),
        ] {
            assert!(is_lan_ip(ip), "expected LAN/loopback allowed: {ip}");
        }
        for ip in [
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(172, 15, 255, 255)),
            IpAddr::V4(Ipv4Addr::new(172, 32, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(192, 169, 0, 1)),
            IpAddr::V6("2001:4860:4860::8888".parse().unwrap()),
            IpAddr::V6("::ffff:8.8.8.8".parse().unwrap()),
        ] {
            assert!(!is_lan_ip(ip), "expected public IP rejected: {ip}");
        }
    }

    #[test]
    fn ecdsa_cert_and_loopback_tls_handshake() {
        let (cert_der, key_der) = generate_self_signed(Some(Ipv4Addr::new(192, 168, 1, 42))).unwrap();
        let cert_pem = pem_encode("CERTIFICATE", &cert_der);
        let key_pem = pem_encode("PRIVATE KEY", &key_der);
        let (loaded, _, _) = build_server_config(cert_pem.as_bytes(), key_pem.as_bytes(), false).unwrap();

        assert_eq!(loaded.info.sha256, sha256_hex(&cert_der));
        assert_eq!(loaded.info.sha256.len(), 64);
        assert_eq!(loaded.info.not_before, "2025-01-01");
        assert_eq!(loaded.info.not_after, "2035-12-31");
        assert!(loaded.info.sans.contains(&"192.168.1.42".to_string()));
        assert!(loaded.info.sans.contains(&"oet213h.local".to_string()));
        assert!(loaded.info.sans.contains(&"localhost".to_string()));
        assert!(loaded.info.sans.contains(&"127.0.0.1".to_string()));

        // Start a mock httpd backend
        let backend = TcpListener::bind("127.0.0.1:0").unwrap();
        let backend_addr = backend.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut s, _)) = backend.accept() {
                let _ = read_http_head(&mut s);
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello");
            }
        });

        // Start TLS listener on loopback ephemeral port
        let tls_l = TcpListener::bind("127.0.0.1:0").unwrap();
        let tls_addr = tls_l.local_addr().unwrap();
        let cfg = loaded.config.clone();
        thread::spawn(move || {
            if let Ok((s, _)) = tls_l.accept() {
                handle_tls_client(s, cfg, backend_addr, |_| None);
            }
        });

        let (peer_der, resp) = tls_get(tls_addr, "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert_eq!(peer_der, cert_der);
        assert!(resp.contains("200 OK") && resp.ends_with("hello"), "{resp}");
    }

    #[test]
    fn tls_set_validates_before_writing() {
        let (cert1, key1) = generate_self_signed(None).unwrap();
        let (_cert2, key2) = generate_self_signed(None).unwrap();

        // Valid PEM and DER pairs build cleanly
        let pem_c = pem_encode("CERTIFICATE", &cert1);
        let pem_k = pem_encode("PRIVATE KEY", &key1);
        assert!(build_server_config(pem_c.as_bytes(), pem_k.as_bytes(), true).is_ok());
        assert!(build_server_config(&cert1, &key1, true).is_ok());

        // Mismatched key is rejected by rustls
        let pem_k2 = pem_encode("PRIVATE KEY", &key2);
        assert!(build_server_config(pem_c.as_bytes(), pem_k2.as_bytes(), true).is_err());

        // Garbage cert/key rejected via request() before touching disk
        assert!(request(Some("set !!! AAAA")).contains("not valid base64"));
        assert!(request(Some("set AAAA !!!")).contains("not valid base64"));
        let bad = base64(b"not a cert");
        let r = request(Some(&format!("set {bad} {bad}")));
        assert!(r.contains("\"ok\":false"), "{r}");
        assert!(request(Some("mode bogus")).contains("usage: editor tls"));
        assert!(request(Some("get")).contains("\"ok\":true"));
    }

    #[test]
    fn local_proxy_auth_and_forwarding() {
        let (cert_der, key_der) = generate_self_signed(None).unwrap();
        let (loaded, _, _) = build_server_config(&cert_der, &key_der, false).unwrap();

        // Mock httpd backend: accepts only "Basic YWRtaW46c2VjcmV0" (admin:secret)
        let httpd = TcpListener::bind("127.0.0.1:0").unwrap();
        let httpd_addr = httpd.local_addr().unwrap();
        thread::spawn(move || {
            for s in httpd.incoming().flatten().take(4) {
                let mut s = s;
                if let Ok((head, _)) = read_http_head(&mut s) {
                    let h = String::from_utf8_lossy(&head);
                    if header_value(&h, "authorization") == Some("Basic YWRtaW46c2VjcmV0") {
                        let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhttpd");
                    } else {
                        let _ = s.write_all(b"HTTP/1.0 401 Unauthorized\r\nContent-Length: 0\r\n\r\n");
                    }
                }
            }
        });

        // Mock local app server: echoes back its received request line and whether Authorization was present
        let app = TcpListener::bind("127.0.0.1:0").unwrap();
        let app_port = app.local_addr().unwrap().port();
        static TEST_APP_PORT: AtomicUsize = AtomicUsize::new(0);
        TEST_APP_PORT.store(app_port as usize, Ordering::SeqCst);
        fn lookup(name: &str) -> Option<u16> {
            if name == "demo" {
                Some(TEST_APP_PORT.load(Ordering::SeqCst) as u16)
            } else {
                None
            }
        }
        thread::spawn(move || {
            if let Ok((mut s, _)) = app.accept() {
                let (head, _) = read_http_head(&mut s).unwrap();
                let h = String::from_utf8_lossy(&head);
                let first = h.lines().next().unwrap_or("");
                let has_auth = header_value(&h, "authorization").is_some();
                let body = format!("{first}|auth={has_auth}");
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(resp.as_bytes());
            }
        });

        // TLS front-end serving 4 requests
        let tls_l = TcpListener::bind("127.0.0.1:0").unwrap();
        let tls_addr = tls_l.local_addr().unwrap();
        let cfg = loaded.config.clone();
        thread::spawn(move || {
            for s in tls_l.incoming().flatten().take(4) {
                let c = cfg.clone();
                thread::spawn(move || handle_tls_client(s, c, httpd_addr, lookup));
            }
        });

        // 1. Unauthenticated /apps/demo/local/hello?x=1 -> 401
        let (_, r1) = tls_get(tls_addr, "GET /apps/demo/local/hello?x=1 HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(r1.starts_with("HTTP/1.1 401") && r1.contains("WWW-Authenticate: Basic realm=\"oetd\""), "{r1}");

        // 2. Wrong credentials -> 401
        let (_, r2) = tls_get(
            tls_addr,
            "GET /apps/demo/local/hello?x=1 HTTP/1.1\r\nHost: localhost\r\nAuthorization: Basic d3Jvbmc6cHc=\r\n\r\n",
        );
        assert!(r2.starts_with("HTTP/1.1 401"), "{r2}");

        // 3. Valid credentials -> proxied to app as GET /hello?x=1 with Authorization stripped!
        let (_, r3) = tls_get(
            tls_addr,
            "GET /apps/demo/local/hello?x=1 HTTP/1.1\r\nHost: localhost\r\nAuthorization: Basic YWRtaW46c2VjcmV0\r\n\r\n",
        );
        assert!(r3.contains("200 OK") && r3.ends_with("GET /hello?x=1 HTTP/1.1|auth=false"), "{r3}");

        // 4. Normal path /index.html -> spliced to httpd directly
        let (_, r4) = tls_get(
            tls_addr,
            "GET /index.html HTTP/1.1\r\nHost: localhost\r\nAuthorization: Basic YWRtaW46c2VjcmV0\r\n\r\n",
        );
        assert!(r4.contains("200 OK") && r4.ends_with("httpd"), "{r4}");
    }

    #[test]
    fn port80_redirect() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((s, _)) = l.accept() {
                handle_http_redirect(s);
            }
        });
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /apps/demo/?a=1 HTTP/1.1\r\nHost: 192.168.1.10:80\r\n\r\n").unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 301 Moved Permanently\r\n"), "{resp}");
        assert!(resp.contains("Location: https://192.168.1.10/apps/demo/?a=1\r\n"), "{resp}");
    }
}
