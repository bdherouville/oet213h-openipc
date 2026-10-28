// oet-data (the stock data partition, named `oet-data` by the kernel's blkdevparts) holds oetd's device configuration in oetd/.
// It is mounted read-only at start; the ext4 superblock decides whether a later write may happen
// (docs/spec/oetd-ui.md §1). Writes go through with_rw(), and only under oetd/.
use std::{
    fs::{self, File},
    os::unix::fs::{FileExt, PermissionsExt},
    path::Path,
    process::Command,
    sync::Mutex,
};

/// The block device named oet-data (`PARTNAME` in sysfs): mmcblk0p4 with the flash layout,
/// mmcblk0p1 on images whose blkdevparts listed it alone.
pub fn part() -> &'static str {
    static P: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let named = fs::read_dir("/sys/class/block").into_iter().flatten().flatten().find(|e| {
            fs::read_to_string(e.path().join("uevent")).is_ok_and(|u| u.lines().any(|l| l == "PARTNAME=oet-data"))
        });
        named.and_then(|e| e.file_name().into_string().ok()).unwrap_or_else(|| "mmcblk0p1".into())
    })
}
/// A settings file of oetd/, if it is there.
pub fn read(name: &str) -> Option<String> {
    fs::read_to_string(format!("{DIR}/{name}")).ok()
}

/// Removes a settings file; one that is not there is fine.
pub fn remove(name: &str) -> Result<(), String> {
    with_rw(|d| match fs::remove_file(format!("{d}/{name}")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{name}: {e}")),
        _ => Ok(()),
    })
}

pub const MNT: &str = "/run/data";
pub const DIR: &str = "/run/data/oetd";

/// Why oetd may not write oet-data, once mount() ran; None = it may.
static BLOCKED: Mutex<Option<Option<String>>> = Mutex::new(None);

pub fn blocked() -> Option<String> {
    BLOCKED.lock().unwrap().clone().unwrap_or(Some("not mounted".into()))
}

/// The ext4 superblock (1024 bytes at offset 1024): Ok when a plain `ro` mount replays nothing.
pub fn check(sb: &[u8]) -> Result<(), &'static str> {
    let u16le = |o: usize| u16::from_le_bytes([sb[o], sb[o + 1]]);
    if sb.len() < 0x64 || u16le(0x38) != 0xEF53 {
        return Err("oet-data is not ext4");
    }
    let (state, incompat) = (u16le(0x3A), u32::from_le_bytes(sb[0x60..0x64].try_into().unwrap()));
    if state & 2 != 0 {
        return Err("oet-data has errors");
    }
    if incompat & 4 != 0 {
        return Err("oet-data needs journal recovery");
    }
    if state & 1 == 0 {
        return Err("oet-data was not cleanly unmounted");
    }
    Ok(())
}

fn mounted() -> bool {
    fs::read_to_string("/proc/mounts").is_ok_and(|m| m.lines().any(|l| l.split(' ').nth(1) == Some(MNT)))
}

/// Mounts oet-data read-only at MNT: `ro` when the superblock is clean, else `ro,noload`
/// (no journal replay) with writes blocked. Prints `OETD data …` either way.
pub fn mount() {
    let dev = format!("/dev/{}", part());
    let sb = File::open(&dev).and_then(|f| {
        let mut b = vec![0; 1024];
        f.read_exact_at(&mut b, 1024).map(|_| b)
    });
    let verdict = match &sb {
        Ok(b) => check(b),
        Err(_) => Err("oet-data is missing"),
    };
    if mounted() {
        println!("OETD data already mounted at {MNT}");
    } else if sb.is_ok() {
        let opts = if verdict.is_ok() { "ro" } else { "ro,noload" };
        let _ = fs::create_dir_all(MNT);
        let ok = Command::new("mount").args(["-t", "ext4", "-o", opts, &dev, MNT]).status().is_ok_and(|s| s.success());
        println!("OETD data mount {opts} {}", if ok { "ok" } else { "failed" });
        if !ok {
            *BLOCKED.lock().unwrap() = Some(Some("mount failed".into()));
            return;
        }
    }
    *BLOCKED.lock().unwrap() = Some(verdict.err().map(String::from));
    if let Some(r) = blocked() {
        println!("OETD data read-only: {r}");
    }
}

/// Everything under oetd/ together, the AREAS apart; a write that would go past it is refused.
const CAP: u64 = 8 << 20;
/// Subdirectories with their own cap: service binaries (go2rtc is about 5 MB), installed apps and their data.
const AREAS: [(&str, u64); 3] = [("services/", 64 << 20), ("apps/", 64 << 20), ("apps-data/", 16 << 20)];
static WRITE: Mutex<()> = Mutex::new(());

fn remount(mode: &str) -> bool {
    Command::new("mount").args(["-o", &format!("remount,{mode}"), MNT]).status().is_ok_and(|s| s.success())
}

/// Runs `f(DIR)` with oet-data remounted rw, one write at a time, then goes back to ro.
pub fn with_rw<T>(f: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
    let _one = WRITE.lock().unwrap();
    if let Some(r) = blocked() {
        return Err(r);
    }
    if !remount("rw") {
        return Err("oet-data remount rw failed".into());
    }
    let r = f(DIR);
    if !remount("ro") {
        println!("OETD storage remount-ro failed");
    }
    r
}

fn size(p: &Path) -> u64 {
    fs::metadata(p).map_or(0, |m| m.len())
}

fn used(dir: &Path) -> u64 {
    let files = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    files.map(|p| if p.is_dir() { used(&p) } else { size(&p) }).sum()
}

/// Writes `dir/name` (§1 step 2): `.tmp` and fsync, the old file to `.prev` when `prev`,
/// the rename, then fsync of the directory. `name` is built by the caller from fixed names.
pub fn save_in(dir: &str, name: &str, bytes: &[u8], prev: bool, mode: u32) -> Result<(), String> {
    let e = |e: std::io::Error| format!("{name}: {e}");
    let path = Path::new(dir).join(name);
    let with = |ext: &str| Path::new(&format!("{}.{ext}", path.display())).to_owned();
    let (tmp, old) = (with("tmp"), with("prev"));
    let parent = path.parent().unwrap();
    let freed = size(&tmp) + size(&path) + if prev { size(&old) } else { 0 };
    let in_area = |a: &str| used(&Path::new(dir).join(a));
    let (area, held, cap) = match AREAS.iter().find(|(a, _)| name.starts_with(a)) {
        Some((a, cap)) => (format!("oetd/{a}"), in_area(a), *cap),
        None => ("oetd/".into(), used(Path::new(dir)) - AREAS.iter().map(|(a, _)| in_area(a)).sum::<u64>(), CAP),
    };
    let after = held - freed + bytes.len() as u64 + if prev { size(&path) } else { 0 };
    if after > cap {
        return Err(format!("{area} would hold {after} bytes, over {} MiB", cap >> 20));
    }
    for d in [Path::new(dir), parent] {
        fs::create_dir_all(d).map_err(e)?;
        fs::set_permissions(d, fs::Permissions::from_mode(0o755)).map_err(e)?;
    }
    let f = File::create(&tmp).map_err(e)?;
    f.write_all_at(bytes, 0).and_then(|_| f.set_permissions(fs::Permissions::from_mode(mode))).and_then(|_| f.sync_all()).map_err(e)?;
    if prev && path.exists() {
        fs::rename(&path, &old).map_err(e)?;
    }
    fs::rename(&tmp, &path).map_err(e)?;
    File::open(parent).and_then(|d| d.sync_all()).map_err(e)
}

#[cfg(test)]
mod tests {
    use super::{check, save_in};
    use std::fs;

    #[test]
    fn save_sequence() {
        let d = std::env::temp_dir().join(format!("oetd-save-{}", std::process::id()));
        let dir = d.to_str().unwrap();
        let _ = fs::remove_dir_all(dir);
        save_in(dir, "ui.conf", b"one", true, 0o644).unwrap();
        assert!(!d.join("ui.conf.prev").exists());
        save_in(dir, "ui.conf", b"two", true, 0o644).unwrap();
        save_in(dir, "ui.conf", b"three", true, 0o644).unwrap();
        assert_eq!(fs::read(d.join("ui.conf")).unwrap(), b"three");
        assert_eq!(fs::read(d.join("ui.conf.prev")).unwrap(), b"two");
        assert!(!d.join("ui.conf.tmp").exists());
        save_in(dir, "images/logo.img", &[7; 1000], false, 0o644).unwrap();
        assert_eq!(super::used(&d), 8 + 1000);
        // The cap counts what the write frees: a 7 MiB image can be replaced by another 8 MiB - 1008 one.
        save_in(dir, "images/big.img", &vec![0; 7 << 20], false, 0o644).unwrap();
        save_in(dir, "images/big.img", &vec![0; (8 << 20) - 1008], false, 0o644).unwrap();
        let e = save_in(dir, "images/more.img", &[0; 1], false, 0o644).unwrap_err();
        assert!(e.contains("over 8 MiB"), "{e}");
        assert!(!d.join("images/more.img").exists() && !d.join("images/more.img.tmp").exists());
        // services/ has its own cap: a 10 MiB binary fits while oetd/ is full.
        save_in(dir, "services/go2rtc/go2rtc", &vec![0; 10 << 20], false, 0o755).unwrap();
        let e = save_in(dir, "services/big/big", &vec![0; 55 << 20], false, 0o755).unwrap_err();
        assert!(e.contains("oetd/services/ would hold") && e.contains("over 64 MiB"), "{e}");
        // So has apps/, apart from services/ and oetd/.
        save_in(dir, "apps/hello/www/big.bin", &vec![0; 60 << 20], false, 0o644).unwrap();
        let e = save_in(dir, "apps/two/x", &vec![0; 5 << 20], false, 0o644).unwrap_err();
        assert!(e.contains("oetd/apps/ would hold"), "{e}");
        fs::remove_dir_all(dir).unwrap();
    }

    fn sb(state: u16, incompat: u32) -> Vec<u8> {
        let mut b = vec![0; 1024];
        b[0x38..0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        b[0x3A..0x3C].copy_from_slice(&state.to_le_bytes());
        b[0x60..0x64].copy_from_slice(&incompat.to_le_bytes());
        b
    }

    #[test]
    fn superblock_verdicts() {
        assert_eq!(check(&sb(1, 0x2C2)), Ok(())); // clean; extents, flex_bg, 64bit-less: other bits are fine
        assert_eq!(check(&sb(1, 0x2C6)), Err("oet-data needs journal recovery"));
        assert_eq!(check(&sb(3, 0x2C2)), Err("oet-data has errors"));
        assert_eq!(check(&sb(0, 0x2C2)), Err("oet-data was not cleanly unmounted"));
        assert_eq!(check(&vec![0; 1024]), Err("oet-data is not ext4"));
        assert_eq!(check(&[0; 16]), Err("oet-data is not ext4"));
    }
}
