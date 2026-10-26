// OTA (docs/spec/oetd-ota.md): stock U-Boot boots the eMMC `kernel` partition
// (`mmc read 0 82000000 8800 8000; bootm`); `ota install` puts a platform RAM image there. The image
// is checked first (uImage header and data CRCs, name OET-OS-RAM:), the partition's current image is
// kept on oet-data as ota/kernel.prev, then the new one is written, flushed and read back from the
// eMMC. U-Boot, its env and kernel_bak are never written.
use crate::{api::esc, data, mcp::crc32};
use std::{
    fs::{self, OpenOptions},
    os::unix::fs::FileExt,
};

const DISK: &str = "/dev/mmcblk0";
const KERNEL: u64 = 0x8800 * 512; // 17 MiB
const SLOT: usize = 0x8000 * 512; // 16 MiB, what U-Boot reads
const PREV: &str = "ota/kernel.prev";
const PLATFORM: &str = "OET-OS-RAM:";

/// A whole uImage at the start of `b`: its name and length (header included).
pub fn uimage(b: &[u8]) -> Result<(String, usize), String> {
    if b.len() < 64 || b[..4] != [0x27, 0x05, 0x19, 0x56] {
        return Err("not a uImage".into());
    }
    let be = |o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap());
    let mut h = b[..64].to_vec();
    h[4..8].fill(0);
    if crc32(&h) != be(4) {
        return Err("uImage header CRC mismatch".into());
    }
    let n = 64 + be(12) as usize;
    if n > SLOT {
        return Err(format!("{n} bytes: over the 16 MiB kernel partition"));
    }
    if b.len() < n || crc32(&b[64..n]) != be(24) {
        return Err("uImage data CRC mismatch, or the file is cut short".into());
    }
    Ok((String::from_utf8_lossy(&b[32..64]).trim_end_matches('\0').to_string(), n))
}

/// A platform image file, whole: (bytes, name).
fn platform(path: &str) -> Result<(Vec<u8>, String), String> {
    let b = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (name, n) = uimage(&b)?;
    if n != b.len() {
        return Err(format!("{path}: {} bytes after the image", b.len() - n));
    }
    if !name.starts_with(PLATFORM) {
        return Err(format!("{name:?} is not an OET-213H platform image ({PLATFORM}…)"));
    }
    Ok((b, name))
}

fn disk() -> Result<fs::File, String> {
    // The soldered eMMC, never an SD card that took its name.
    let t = fs::read_to_string("/sys/block/mmcblk0/device/type").unwrap_or_default();
    if t.trim() != "MMC" {
        return Err(format!("{DISK} is not the eMMC (type {:?})", t.trim()));
    }
    OpenOptions::new().read(true).write(true).open(DISK).map_err(|e| format!("{DISK}: {e}"))
}

fn slot() -> Result<Vec<u8>, String> {
    let mut b = vec![0; SLOT];
    disk()?.read_exact_at(&mut b, KERNEL).map_err(|e| format!("{DISK}: {e}"))?;
    Ok(b)
}

/// Keeps the partition's image as ota/kernel.prev, writes `img`, reads it back from the eMMC.
fn put(img: &[u8]) -> Result<Option<String>, String> {
    let cur = slot()?;
    let kept = match uimage(&cur) {
        Ok((name, n)) => {
            data::with_rw(|d| data::save_in(d, PREV, &cur[..n], false, 0o600))?;
            Some(name)
        }
        Err(_) => None, // nothing bootable there to keep
    };
    let f = disk()?;
    let e = |e: std::io::Error| format!("{DISK}: {e}");
    f.write_all_at(img, KERNEL).and_then(|_| f.sync_all()).map_err(e)?;
    // Read back from the eMMC, not from the page cache.
    let _ = fs::write("/proc/sys/vm/drop_caches", "1");
    let mut back = vec![0; img.len()];
    f.read_exact_at(&mut back, KERNEL).map_err(e)?;
    if back != img {
        return Err("the read-back differs: do not reboot; run `ota install` again or `ota rollback`".into());
    }
    println!("OETD ota wrote {} bytes at {KERNEL}; kept {kept:?}", img.len());
    Ok(kept)
}

fn name_json(r: Result<(String, usize), String>) -> String {
    r.map_or("null".into(), |(n, b)| format!("{{\"name\":{},\"bytes\":{b}}}", esc(&n)))
}

/// `ota get | check <file> | install <file> | rollback`. Socket only: neither the editor's CGI nor
/// the MCP tools pass `ota`.
pub fn request(sub: &str, arg: Option<&str>) -> String {
    let prev = || fs::read(format!("{}/{PREV}", data::DIR)).map_err(|e| e.to_string()).and_then(|b| uimage(&b));
    let r = match (sub, arg) {
        ("get", None) => slot().map(|s| format!("\"kernel\":{},\"prev\":{}", name_json(uimage(&s)), name_json(prev()))),
        ("check", Some(p)) => platform(p).map(|(b, n)| format!("\"name\":{},\"bytes\":{}", esc(&n), b.len())),
        ("install", Some(p)) => platform(p).and_then(|(b, n)| {
            put(&b).map(|k| format!("\"name\":{},\"bytes\":{},\"kept\":{},\"next\":\"reboot to run it\"", esc(&n), b.len(), k.map_or("null".into(), |k| esc(&k))))
        }),
        // Swaps: the image being replaced becomes kernel.prev, so a rollback can be undone.
        ("rollback", None) => fs::read(format!("{}/{PREV}", data::DIR))
            .map_err(|e| format!("{PREV}: {e}"))
            .and_then(|b| uimage(&b).map(|(n, len)| (b[..len].to_vec(), n)))
            .and_then(|(b, n)| put(&b).map(|_| format!("\"name\":{},\"next\":\"reboot to run it\"", esc(&n)))),
        _ => Err("usage: ota get | check <file> | install <file> | rollback".into()),
    };
    match r {
        Ok(f) => format!("{{\"ok\":true,{f}}}"),
        Err(e) => format!("{{\"ok\":false,\"error\":{}}}", esc(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A uImage as mkimage writes it: header CRC over the header with its CRC field zeroed.
    fn mk(name: &str, data: &[u8]) -> Vec<u8> {
        let mut h = vec![0u8; 64];
        h[..4].copy_from_slice(&[0x27, 0x05, 0x19, 0x56]);
        h[12..16].copy_from_slice(&(data.len() as u32).to_be_bytes());
        h[24..28].copy_from_slice(&crc32(data).to_be_bytes());
        h[32..32 + name.len()].copy_from_slice(name.as_bytes());
        let c = crc32(&h);
        h[4..8].copy_from_slice(&c.to_be_bytes());
        h.extend_from_slice(data);
        h
    }

    #[test]
    fn images() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "zlib's CRC-32, as mkimage uses");
        let img = mk("OET-OS-RAM:abc", b"kernel and initramfs");
        assert_eq!(uimage(&img), Ok(("OET-OS-RAM:abc".into(), img.len())));
        let mut tail = img.clone();
        tail.extend([0; 100]);
        assert_eq!(uimage(&tail).unwrap().1, img.len(), "the partition holds the image, then old bytes");
        let mut bad = img.clone();
        bad[70] ^= 1;
        assert!(uimage(&bad).unwrap_err().contains("data CRC"));
        bad = img.clone();
        bad[40] ^= 1;
        assert!(uimage(&bad).unwrap_err().contains("header CRC"));
        assert!(uimage(&img[..img.len() - 1]).unwrap_err().contains("cut short"));
        assert!(uimage(b"hello").unwrap_err().contains("not a uImage"));

        let dir = std::env::temp_dir().join(format!("oetd-ota-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = |n: &str, b: &[u8]| {
            let p = dir.join(n);
            fs::write(&p, b).unwrap();
            p.to_str().unwrap().to_string()
        };
        let ok = f("ok", &img);
        assert_eq!(request("check", Some(&ok)), format!("{{\"ok\":true,\"name\":\"OET-OS-RAM:abc\",\"bytes\":{}}}", img.len()));
        assert!(request("check", Some(&f("stock", &mk("Linux-4.9.37", b"x")))).contains("not an OET-213H platform image"));
        assert!(request("check", Some(&f("tail", &tail))).contains("100 bytes after the image"));
        // No eMMC on the host: install stops before any write.
        assert!(request("install", Some(&ok)).contains("is not the eMMC"));
        assert!(request("bogus", None).contains("usage: ota"));
        fs::remove_dir_all(dir).unwrap();
    }
}
