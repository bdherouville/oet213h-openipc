// One module per peripheral, keyed by the `oetd id` of INDEX.md.
use crate::{state::State, ui};
use std::{
    fs,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub mod backlight;
pub mod buzzer;
pub mod camera;
pub mod display;
pub mod lights;
pub mod mic;
pub mod network;
pub mod rfid;
pub mod rtc;
pub mod speaker;
pub mod status_led;
pub mod storage;
pub mod temp;
pub mod touch;
pub mod usb;

/// Also the tile order on the screen.
pub const IDS: [&str; 15] = [
    // left of the video, top to bottom
    camera::ID, touch::ID, rfid::ID, mic::ID, display::ID,
    // right of the video
    status_led::ID, buzzer::ID, speaker::ID, lights::ID, backlight::ID,
    // rows below the video
    network::ID, usb::ID, rtc::ID, storage::ID, temp::ID,
];

pub fn has(id: &str) -> bool {
    IDS.contains(&id)
}

/// Starts every backend; each owns its thread. The display goes first so the screen is cleared.
pub fn spawn_all(st: &Arc<State>) {
    display::spawn(st);
    rfid::spawn(st);
    status_led::spawn(st);
    buzzer::spawn(st);
    backlight::spawn(st);
    lights::spawn(st);
    speaker::spawn(st);
    mic::spawn(st);
    touch::spawn(st);
    network::spawn(st);
    usb::spawn(st);
    rtc::spawn(st);
    storage::spawn(st);
    temp::spawn(st);
    camera::spawn(st);
}

/// `set <id> <value>`.
pub fn set(id: &str, value: &str, st: &Arc<State>) -> Result<(), String> {
    match id {
        camera::ID => camera::set(value, st),
        status_led::ID => status_led::set(value, st),
        buzzer::ID => buzzer::set(value, st),
        speaker::ID => speaker::set(value, st),
        mic::ID => mic::set(value, st),
        lights::ID => lights::set(value, st),
        backlight::ID => backlight::set(value, st),
        rtc::ID => rtc::set(value, st),
        display::ID => display::set(value, st),
        _ if has(id) => Err(format!("{id} is read-only")),
        _ => Err(format!("no backend for {id}")),
    }
}

/// A finger went down at (x, y): wake the screen, then run the action of the tile under it.
pub fn on_touch(x: i32, y: i32, st: &Arc<State>) {
    if backlight::wake(st) {
        return; // the screen was dark: this touch only wakes it
    }
    let Some(i) = ui::hit(x, y) else { return };
    let st = st.clone();
    // Actions can take seconds (a tone); the touch thread must not wait for them.
    thread::spawn(move || {
        let r = match IDS[i] {
            camera::ID => camera::cycle_antiflicker(&st),
            status_led::ID => status_led::cycle(&st),
            buzzer::ID => buzzer::set("beep", &st),
            speaker::ID => speaker::set("tone 1000 500", &st),
            lights::ID => lights::cycle(&st),
            backlight::ID => backlight::off_for(Duration::from_secs(3), &st),
            display::ID => display::set("test", &st),
            _ => Ok(()),
        };
        if let Err(e) = r {
            eprintln!("oetd: tap {}: {e}", IDS[i]);
        }
    });
}

/// Stores a state value and the text of its tile.
pub fn publish(st: &State, id: &str, json: &str, tile: &str) {
    st.set(id, json);
    st.set_tile(id, tile);
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Drives a GPIO through sysfs. `direction high|low` sets the level atomically on first use.
pub fn gpio(n: u32, on: bool) -> Result<(), String> {
    let d = format!("/sys/class/gpio/gpio{n}");
    if !Path::new(&d).exists() {
        fs::write("/sys/class/gpio/export", n.to_string()).map_err(|e| format!("export {n}: {e}"))?;
    }
    fs::write(format!("{d}/direction"), if on { "high" } else { "low" }).map_err(|e| format!("gpio{n} direction: {e}"))?;
    fs::write(format!("{d}/value"), if on { "1" } else { "0" }).map_err(|e| format!("gpio{n} value: {e}"))
}

pub fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1}G", b as f64 / (1u64 << 30) as f64),
        b => format!("{}M", b >> 20),
    }
}

pub fn on_off(v: &str) -> Option<bool> {
    match v.trim() {
        "on" | "1" | "true" => Some(true),
        "off" | "0" | "false" => Some(false),
        _ => None,
    }
}

/// Runs `f` every `secs` on its own thread.
pub fn every(secs: f64, mut f: impl FnMut() + Send + 'static) {
    thread::spawn(move || loop {
        f();
        thread::sleep(Duration::from_secs_f64(secs));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_spec_id_has_a_backend() {
        for s in crate::spec::SPEC {
            assert!(super::has(s.0), "no backend for {}", s.0);
        }
    }

    #[test]
    fn helpers() {
        assert_eq!(super::human(30579621888), "28.5G");
        assert_eq!(super::human(300 << 20), "300M");
        assert_eq!(super::on_off("off"), Some(false));
        assert_eq!(super::on_off("maybe"), None);
    }
}
