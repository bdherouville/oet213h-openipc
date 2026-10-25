// Mass-storage sticks from /sys/block/sd*. Mounting is an application decision.
// ponytail: port and VID:PID of usb.md are not reported yet; they need a walk up the sysfs device links.
use super::{every, human, publish, read};
use crate::{api::esc, state::State};
use std::{fs, sync::Arc};

pub const ID: &str = "usb";

pub fn spawn(st: &Arc<State>) {
    let st = st.clone();
    every(1.0, move || {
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
        let list: Vec<String> = devs.iter().map(|(n, b)| format!("{{\"block\":{},\"size_bytes\":{b}}}", esc(n))).collect();
        let tile = match devs.first() {
            None => "none".into(),
            Some((n, b)) => format!("{n}\n{}", human(*b)),
        };
        publish(&st, ID, &format!("{{\"devices\":[{}]}}", list.join(",")), &tile);
    });
}
