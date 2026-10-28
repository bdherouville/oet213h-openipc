// Mass-storage sticks from /sys/block/sd*. `set usb mount` mounts the first one for apps (media),
// rw but noexec/nosuid/nodev, at /run/usb/<partition>; a stick pulled out while mounted is let go.
// ponytail: port and VID:PID of usb.md are not reported yet; they need a walk up the sysfs device links.
use super::{every, human, publish, read};
use crate::{api::esc, state::State};
use std::{fs, process::Command, sync::Arc};

pub const ID: &str = "usb";
const ROOT: &str = "/run/usb";

/// Where /run/usb/<part> is mounted from, as /proc/mounts says: (partition, mount point).
fn mounts() -> Vec<(String, String)> {
    let m = fs::read_to_string("/proc/mounts").unwrap_or_default();
    m.lines().filter_map(|l| {
        let mut w = l.split(' ');
        let (dev, at) = (w.next()?.strip_prefix("/dev/")?, w.next()?);
        at.starts_with(&format!("{ROOT}/")).then(|| (dev.to_string(), at.to_string()))
    }).collect()
}

/// The filesystem of a stick: its first partition, or the whole disk when it has none.
fn part(block: &str) -> String {
    let p = format!("{block}1");
    if fs::metadata(format!("/sys/block/{block}/{p}")).is_ok() { p } else { block.into() }
}

fn umount(at: &str) -> Result<(), String> {
    let ok = Command::new("umount").arg(at).status().is_ok_and(|s| s.success())
        || Command::new("umount").args(["-l", at]).status().is_ok_and(|s| s.success());
    let _ = fs::remove_dir(at);
    if ok { Ok(()) } else { Err(format!("umount {at} failed")) }
}

/// `mount`: the first stick at /run/usb/<partition>; `unmount`: every one (flushes the writes).
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    let r = mount_or_unmount(value);
    poll(st); // `get usb` shows the change at once, not at the next 1 s poll
    r
}

fn mount_or_unmount(value: &str) -> Result<(), String> {
    match value.trim() {
        "mount" => {
            let block = fs::read_dir("/sys/block").into_iter().flatten().flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("sd")).min().ok_or("no USB stick")?;
            let p = part(&block);
            if mounts().iter().any(|m| m.0 == p) {
                return Ok(());
            }
            let at = format!("{ROOT}/{p}");
            fs::create_dir_all(&at).map_err(|e| format!("{at}: {e}"))?;
            // An explicit type: BusyBox's autodetect tries yaffs on a block device and spins there.
            let ok = ["vfat", "ext4"].iter().any(|t| {
                Command::new("mount").args(["-t", t, "-o", "rw,noexec,nosuid,nodev,noatime", &format!("/dev/{p}"), &at]).status().is_ok_and(|s| s.success())
            });
            if !ok {
                let _ = fs::remove_dir(&at);
                return Err(format!("mount /dev/{p} failed (vfat and ext4 are known)"));
            }
            Ok(())
        }
        "unmount" => mounts().iter().try_for_each(|(_, at)| umount(at)),
        _ => Err("usage: mount | unmount".into()),
    }
}

pub fn spawn(st: &Arc<State>) {
    let st = st.clone();
    every(1.0, move || poll(&st));
}

/// Publishes the sticks and their mounts; a stick gone while mounted is let go first.
fn poll(st: &State) {
    let mut devs: Vec<(String, u64)> = fs::read_dir("/sys/block")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let sectors = read(&format!("/sys/block/{name}/size"))?.parse::<u64>().ok()?;
            name.starts_with("sd").then_some((name, sectors * 512))
        })
        .collect();
    devs.sort();
    let m = mounts();
    for (p, at) in &m {
        if fs::metadata(format!("/dev/{p}")).is_err() {
            println!("OETD usb {p} gone while mounted at {at}");
            let _ = umount(at);
        }
    }
    let list: Vec<String> = devs.iter().map(|(n, b)| {
        let at = m.iter().find(|(p, _)| *p == part(n)).map_or("null".into(), |(_, at)| esc(at));
        format!("{{\"block\":{},\"size_bytes\":{b},\"mount\":{at}}}", esc(n))
    }).collect();
    let tile = match devs.first() {
        None => "none".into(),
        Some((n, b)) => format!("{n}\n{}", human(*b)),
    };
    publish(st, ID, &format!("{{\"devices\":[{}]}}", list.join(",")), &tile);
}
