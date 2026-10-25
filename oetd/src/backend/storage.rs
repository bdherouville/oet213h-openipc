// The eMMC data partition, size and mount state only. oetd never writes it (emmc.md).
use super::{every, human, publish, read};
use crate::state::State;
use std::sync::Arc;

pub const ID: &str = "storage";
const PART: &str = "mmcblk0p1";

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
        let bytes = size(&read("/proc/partitions").unwrap_or_default(), PART);
        let mounted = read("/proc/mounts").is_some_and(|m| m.lines().any(|l| l.starts_with(&format!("/dev/{PART} "))));
        let tile = bytes.map_or("n/a".into(), |b| format!("{}\n{}", human(b), if mounted { "mounted" } else { "unmounted" }));
        publish(&st, ID, &format!("{{\"mounted\":{mounted},\"size_bytes\":{}}}", bytes.map_or("null".into(), |b| b.to_string())), &tile);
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
