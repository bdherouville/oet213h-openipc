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

pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    apply(on_off(value).ok_or("usage: on | off")?, st)
}

/// Lights the screen if it was dark; true when it was.
pub fn wake(st: &Arc<State>) -> bool {
    if ON.load(Ordering::SeqCst) {
        return false;
    }
    let _ = apply(true, st);
    true
}

pub fn off_for(d: Duration, st: &Arc<State>) -> Result<(), String> {
    apply(false, st)?;
    let (gen, st) = (GEN.load(Ordering::SeqCst), st.clone());
    thread::sleep(d);
    if GEN.load(Ordering::SeqCst) == gen {
        apply(true, &st)?;
    }
    Ok(())
}
