// oet-data (/dev/mmcblk0p1, the stock data partition) holds oetd's device configuration in oetd/.
// It is mounted read-only at start; the ext4 superblock decides whether a later write may happen
// (docs/spec/oetd-ui.md §1). Nothing here writes the partition.
use std::{
    fs::{self, File},
    os::unix::fs::FileExt,
    process::Command,
    sync::Mutex,
};

pub const DEV: &str = "/dev/mmcblk0p1";
pub const MNT: &str = "/run/data";
pub const DIR: &str = "/run/data/oetd";

/// Why oetd may not write oet-data, once mount() ran; None = it may (writes come with step 3).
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
    let sb = File::open(DEV).and_then(|f| {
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
        let ok = Command::new("mount").args(["-t", "ext4", "-o", opts, DEV, MNT]).status().is_ok_and(|s| s.success());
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

#[cfg(test)]
mod tests {
    use super::check;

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
