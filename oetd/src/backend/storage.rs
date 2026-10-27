// The eMMC data partition: size, mount mode, and whether oetd may write its oetd/ directory (emmc.md).
use super::{every, human, publish, read};
use crate::{api::esc, data, state::State};
use std::{path::Path, sync::Arc};

pub const ID: &str = "storage";

/// Size in bytes of `part` from /proc/partitions text (1 KiB blocks).
pub fn size(partitions: &str, part: &str) -> Option<u64> {
    partitions.lines().find_map(|l| {
        let c: Vec<&str> = l.split_whitespace().collect();
        (c.len() == 4 && c[3] == part).then(|| c[2].parse::<u64>().ok().map(|k| k * 1024))?
    })
}

pub fn spawn(st: &Arc<State>) {
    let st = st.clone();
    every(10.0, move || {
        let part = data::part();
        let bytes = size(&read("/proc/partitions").unwrap_or_default(), part);
        // The mount options of oet-data: `ro`, `rw` (during a write) or absent.
        let mode = read("/proc/mounts").and_then(|m| {
            m.lines().find(|l| l.starts_with(&format!("/dev/{part} "))).and_then(|l| l.split(' ').nth(3)?.split(',').next().map(String::from))
        });
        let oetd_dir = Path::new(data::DIR).is_dir();
        let reason = data::blocked();
        let tile = bytes.map_or("n/a".into(), |b| format!("{}\n{}", human(b), mode.as_deref().unwrap_or("unmounted")));
        let json = format!(
            "{{\"mounted\":{},\"size_bytes\":{},\"oetd_dir\":{oetd_dir},\"writable\":{},\"reason\":{}}}",
            mode.is_some(),
            bytes.map_or("null".into(), |b| b.to_string()),
            reason.is_none(),
            reason.as_deref().map_or("null".into(), esc)
        );
        publish(&st, ID, &json, &tile);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn size_from_proc_partitions() {
        let p = "major minor  #blocks  name\n\n 179        0    3866624 mmcblk0\n 179        1    3003392 mmcblk0p1\n";
        assert_eq!(super::size(p, "mmcblk0p1"), Some(3003392 * 1024));
        assert_eq!(super::size(p, "mmcblk0p9"), None);
    }
}
