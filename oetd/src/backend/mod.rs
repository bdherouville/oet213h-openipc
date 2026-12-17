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
pub mod button_open;
pub mod buzzer;
pub mod camera;
pub mod display;
pub mod door_contact;
pub mod lights;
pub mod lock;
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

/// Also the tile order on the screen (first 15 tiles in default.ui, followed by terminal-block I/O).
pub const IDS: [&str; 18] = [
    // left of the video, top to bottom
    camera::ID, touch::ID, rfid::ID, mic::ID, display::ID,
    // right of the video
    status_led::ID, buzzer::ID, speaker::ID, lights::ID, backlight::ID,
    // rows below the video
    network::ID, usb::ID, rtc::ID, storage::ID, temp::ID,
    // terminal-block access control I/O
    lock::ID, door_contact::ID, button_open::ID,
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
    lock::spawn(st);
    door_contact::spawn(st);
    button_open::spawn(st);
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
        lock::ID => lock::set(value, st),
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

/// A finger went down: when the topmost visible widget under it is an `ink`, a stroke starts there and the
/// ink's name and origin come back (the touch is not a press). A dark screen only wakes.
#[allow(clippy::type_complexity)]
pub fn ink_begin(x: i32, y: i32, st: &Arc<State>) -> Option<(String, (i32, i32), (u16, usize))> {
    let (_, l) = layout::current();
    let c = layout::ctx(&l);
    let (ux, uy) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
    let i = (0..l.widgets.len()).rev().filter(|i| l.visible(*i, &c)).find(|&i| {
        let w = &l.widgets[i];
        let touchable = matches!(w.kind, layout::Kind::Tile { .. } | layout::Kind::Button { .. } | layout::Kind::Ink { .. });
        touchable && ux >= w.x && ux < w.x + w.w && uy >= w.y && uy < w.y + w.h
    })?;
    let w = &l.widgets[i];
    let layout::Kind::Ink { name, color, width } = &w.kind else { return None };
    if backlight::wake(st) {
        return None;
    }
    let ink = (name.clone(), (w.x as i32, w.y as i32), (*color, *width));
    layout::ink_point(name, true, (x - ink.1 .0, y - ink.1 .1), ink.2);
    Some(ink)
}

pub fn ink_move((name, (ox, oy), pen): &(String, (i32, i32), (u16, usize)), x: i32, y: i32) {
    layout::ink_point(name, false, (x - ox, y - oy), *pen);
}

static INKS: AtomicU64 = AtomicU64::new(0);

/// The stroke is done: apps see `ink {"name","strokes","seq"}` on `subscribe`.
pub fn ink_end((name, ..): (String, (i32, i32), (u16, usize)), st: &Arc<State>) {
    let n = layout::ink(&name, false, |i| i.strokes.len());
    let seq = INKS.fetch_add(1, Ordering::SeqCst) + 1;
    st.set("ink", &format!("{{\"name\":{},\"strokes\":{n},\"seq\":{seq}}}", esc(&name)));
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

/// Exports a GPIO and configures its direction to `in` for read-only polling.
pub fn gpio_in(n: u32) -> Result<(), String> {
    let d = format!("/sys/class/gpio/gpio{n}");
    if !Path::new(&d).exists() {
        fs::write("/sys/class/gpio/export", n.to_string()).map_err(|e| format!("export {n}: {e}"))?;
    }
    fs::write(format!("{d}/direction"), "in").map_err(|e| format!("gpio{n} direction: {e}"))
}

/// Reads the current logic level of an exported input GPIO.
pub fn gpio_read(n: u32) -> Option<bool> {
    match read(&format!("/sys/class/gpio/gpio{n}/value")).as_deref() {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

/// N-sample debouncer for polled binary GPIO inputs.
pub struct Debounce {
    stable: bool,
    pending: bool,
    streak: u8,
    threshold: u8,
}

impl Debounce {
    pub const fn new(initial: bool, threshold: u8) -> Self {
        Self { stable: initial, pending: initial, streak: 0, threshold }
    }

    /// Feeds one raw sample; returns `Some(new_state)` when the debounced state changes.
    pub fn push(&mut self, raw: bool) -> Option<bool> {
        if raw == self.stable {
            self.pending = raw;
            self.streak = 0;
            return None;
        }
        if raw == self.pending {
            self.streak = self.streak.saturating_add(1);
        } else {
            self.pending = raw;
            self.streak = 1;
        }
        if self.streak >= self.threshold.max(1) {
            self.stable = raw;
            self.streak = 0;
            Some(raw)
        } else {
            None
        }
    }

    #[cfg(test)]
    pub const fn state(&self) -> bool {
        self.stable
    }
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
    fn a_finger_on_an_ink_draws_and_reads_back() {
        let _screen = layout::TEST_SCREEN.lock().unwrap();
        let src = "oetd-ui 1\nvideo none\nink name=sig x=100 y=200 w=300 h=200 color=#ff0000 width=4\nbutton x=0 y=0 w=50 h=50 text=a tap=\"event a\"\n";
        layout::install(layout::parse(src, &[], &|_| None).unwrap());
        let st = Arc::new(State::default());
        let rx = st.subscribe();
        assert!(ink_begin(10, 10, &st).is_none(), "a button is not an ink");
        let ink = ink_begin(110, 210, &st).unwrap();
        ink_move(&ink, 150, 260);
        ink_move(&ink, 150, 260); // a repeated point is not stored
        ink_end(ink, &st);
        let (id, v) = rx.try_recv().unwrap();
        assert_eq!(id, "ink");
        assert!(v.starts_with("{\"name\":\"sig\",\"strokes\":1,\"seq\":"), "{v}");
        let r = crate::api::reply("ui ink sig", &st);
        assert_eq!(r, "{\"ok\":true,\"box\":[100,200,300,200],\"strokes\":[{\"color\":\"#ff0000\",\"width\":4,\"points\":[[10,10],[50,60]]}]}");
        let mut fb = vec![0u16; crate::ui::W * crate::ui::H];
        let l = layout::current().1;
        crate::ui::render(&mut fb, &l, &crate::ui::Live { tile: &|_| (String::new(), false), get: &|_| None, flash: None, ctx: &layout::ctx(&l) });
        assert_eq!(fb[235 * crate::ui::W + 130], 0x8000 | 31 << 10, "the stroke is on screen");
        assert_eq!(crate::api::reply("ui ink-width sig 99", &st), crate::api::err("width 99: expected 1-64"));
        assert_eq!(crate::api::reply("ui ink-color sig #00ff00", &st), "{\"ok\":true}");
        let ink = ink_begin(120, 220, &st).unwrap();
        ink_end(ink, &st);
        assert!(crate::api::reply("ui ink sig", &st).contains("{\"color\":\"#00ff00\",\"width\":4,\"points\":[[20,20]]}"));
        assert_eq!(crate::api::reply("ui ink-undo sig", &st), "{\"ok\":true}");
        assert_eq!(layout::ink("sig", false, |i| i.strokes.len()), 1);
        crate::api::reply("ui ink-clear sig", &st);
        assert!(crate::api::reply("ui ink sig", &st).ends_with("\"strokes\":[]}"));
        layout::install(layout::builtin());
    }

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
