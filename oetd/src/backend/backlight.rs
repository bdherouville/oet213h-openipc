// GPIO67 switches the panel light (backlight.md): on/off only, and any touch wakes it.
use super::{gpio, on_off, publish};
use crate::state::State;
use std::{
    sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Arc},
    thread,
    time::Duration,
};

pub const ID: &str = "backlight";
const GPIO: u32 = 67;
static ON: AtomicBool = AtomicBool::new(true); // U-Boot leaves it lit
static GEN: AtomicU64 = AtomicU64::new(0); // bumped by every change, so a stale timer does nothing

pub fn spawn(st: &Arc<State>) {
    publish(st, ID, "{\"on\":true}", "on");
}

fn apply(on: bool, st: &State) -> Result<(), String> {
    GEN.fetch_add(1, Ordering::SeqCst);
    gpio(GPIO, on)?;
    ON.store(on, Ordering::SeqCst);
    publish(st, ID, &format!("{{\"on\":{on}}}"), if on { "on" } else { "off" });
    Ok(())
}

/// `on`, `off`, or `off <s>`: dark for 1-60 s, then lit again (any touch wakes it sooner).
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    match value.split_whitespace().collect::<Vec<_>>()[..] {
        ["off", s] => off_for(Duration::from_secs(seconds(s)?), st),
        _ => apply(on_off(value).ok_or("usage: on | off | off <1-60>")?, st),
    }
}

fn seconds(s: &str) -> Result<u64, String> {
    s.parse().ok().filter(|n| (1..=60).contains(n)).ok_or_else(|| format!("off {s}: expected 1-60 seconds"))
}

/// Lights the screen if it was dark; true when it was.
pub fn wake(st: &Arc<State>) -> bool {
    if ON.load(Ordering::SeqCst) {
        return false;
    }
    let _ = apply(true, st);
    true
}

/// Returns at once; a timer lights the screen again unless something changed it meanwhile.
fn off_for(d: Duration, st: &Arc<State>) -> Result<(), String> {
    apply(false, st)?;
    let (gen, st) = (GEN.load(Ordering::SeqCst), st.clone());
    thread::spawn(move || {
        thread::sleep(d);
        if GEN.load(Ordering::SeqCst) == gen {
            let _ = apply(true, &st);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn off_seconds() {
        assert_eq!(super::seconds("3"), Ok(3));
        assert!(super::seconds("0").is_err() && super::seconds("61").is_err() && super::seconds("x").is_err());
    }
}
