// eth0 from sysfs plus its IPv4 address (getifaddrs in the C shim).
use super::{every, publish, read};
use crate::{api::esc, ffi, state::State};
use std::sync::Arc;

pub const ID: &str = "network";
const IF: &str = "eth0";

pub fn spawn(st: &Arc<State>) {
    let st = st.clone();
    every(1.0, move || {
        let link = read(&format!("/sys/class/net/{IF}/carrier")).as_deref() == Some("1");
        // speed reads as an error or -1 while there is no link
        let speed: i64 = if link { read(&format!("/sys/class/net/{IF}/speed")).and_then(|s| s.parse().ok()).unwrap_or(0) } else { 0 };
        let mac = read(&format!("/sys/class/net/{IF}/address")).unwrap_or_default();
        let ip = ffi::ipv4(IF);
        let json = format!(
            "{{\"link\":{link},\"speed\":{speed},\"mac\":{},\"ipv4\":{}}}",
            esc(&mac),
            ip.as_deref().map_or("null".into(), esc)
        );
        let l1 = if link { format!("up {speed}M") } else { "down".into() };
        publish(&st, ID, &json, &format!("{l1}\n{}", ip.as_deref().unwrap_or("no ip").split('/').next().unwrap()));
    });
}
