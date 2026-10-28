// One module per peripheral, keyed by the `oetd id` of INDEX.md.
use crate::{api::esc, layout, state::State};
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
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
        usb::ID => usb::set(value, st),
        _ if has(id) => Err(format!("{id} is read-only")),
        _ => Err(format!("no backend for {id}")),
    }
}

/// A finger went down at (x, y): wake the dark screen, or highlight the widget under it. Returns the
/// (layout generation, widget) the release must land on.
pub fn on_press(x: i32, y: i32, st: &Arc<State>) -> Option<(u64, usize)> {
    if backlight::wake(st) {
        return None; // the screen was dark: this touch only wakes it
    }
    let (gen, l) = layout::current();
    let (i, _) = l.hit_in(x, y, &layout::ctx(&l))?;
    display::flash(i);
    Some((gen, i))
}

static EVENTS: AtomicU64 = AtomicU64::new(0);

/// The finger went up at (x, y): run the tap if it is still on the widget it pressed, in the same
/// layout. Sliding off cancels.
pub fn on_release(x: i32, y: i32, pressed: Option<(u64, usize)>, st: &Arc<State>) {
    let Some((gen, i)) = pressed else { return };
    let (now, l) = layout::current();
    let c = layout::ctx(&l);
    let Some((j, tap)) = l.hit_in(x, y, &c).filter(|h| h.0 == i && now == gen) else { return };
    if let Some(name) = tap.strip_prefix("event ") {
        // The seq makes every tap a new value, so `subscribe` sees each one.
        let page = c.page.map_or("", |p| l.pages[p].as_str());
        let seq = EVENTS.fetch_add(1, Ordering::SeqCst) + 1;
        st.set("event", &format!("{{\"name\":{},\"page\":{},\"widget\":{j},\"seq\":{seq}}}", esc(name), esc(page)));
        return;
    }
    if let Some(p) = tap.strip_prefix("page ") {
        if let Err(e) = layout::set_page(p) {
            println!("OETD tap error {tap}: {e}");
        }
        st.set("page", &format!("{{\"name\":{}}}", esc(p)));
        return;
    }
    let (tap, st) = (tap.to_string(), st.clone());
    // Actions can take seconds (a tone); the touch thread must not wait for them.
    thread::spawn(move || {
        if let Err(e) = run_tap(&tap, &st) {
            println!("OETD tap error {tap}: {e}");
        }
    });
}

/// A `set <id> <value>` tap, as checked by layout::parse.
pub fn run_tap(tap: &str, st: &Arc<State>) -> Result<(), String> {
    let mut w = tap.splitn(3, ' ');
    match (w.next(), w.next(), w.next()) {
        (Some("set"), Some(id), Some(v)) => set(id, v, st),
        _ => Err("not a set request".into()),
    }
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
    use super::*;

    #[test]
    fn taps_fire_on_release_inside_the_pressed_widget() {
        let _screen = layout::TEST_SCREEN.lock().unwrap();
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/ui/ok/pages.conf")).unwrap();
        layout::install(layout::parse(&src, &layout::ids(), &|_| None).unwrap());
        layout::set_var("ring_ok", "1").unwrap();
        let st = Arc::new(State::default());
        let rx = st.subscribe();
        // Slide off the button before releasing: nothing happens.
        let p = on_press(300, 840, &st);
        assert!(p.is_some());
        on_release(300, 700, p, &st);
        assert!(rx.try_recv().is_err());
        // Press and release on it: one event, with its page.
        on_release(300, 850, on_press(300, 840, &st), &st);
        let (id, v) = rx.try_recv().unwrap();
        assert_eq!(id, "event");
        assert!(v.starts_with("{\"name\":\"ring\",\"page\":\"home\",\"widget\":2,\"seq\":"), "{v}");
        // A page tap switches the page on release.
        on_release(300, 950, on_press(300, 950, &st), &st);
        assert_eq!(layout::page(), "more");
        assert_eq!(rx.try_recv().unwrap(), ("page".into(), "{\"name\":\"more\"}".into()));
        // A press in one layout and a release in another does nothing.
        let p = on_press(300, 950, &st);
        layout::install(layout::builtin());
        on_release(300, 950, p, &st);
        assert!(rx.try_recv().is_err());
    }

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
