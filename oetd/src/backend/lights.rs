// GPIO54/55 (lights.md): pads 0x111F0024/28 must read 0x600 (GPIO function) first.
// ponytail: GPIO54 = white, GPIO55 = ir is a guess; lights.md did not record which is which.
use super::{gpio, on_off, publish};
use crate::{ffi, state::State};
use std::sync::{atomic::{AtomicU8, Ordering}, Arc};

pub const ID: &str = "lights";
const WHITE: u32 = 54;
const IR: u32 = 55;
static BITS: AtomicU8 = AtomicU8::new(0); // bit 0 white, bit 1 ir

pub fn spawn(st: &Arc<State>) {
    let pads = ffi::mem_write(0x111F0024, 0x600) && ffi::mem_write(0x111F0028, 0x600);
    if !pads {
        eprintln!("oetd: lights: cannot set the pads through /dev/mem");
    }
    for g in [WHITE, IR] {
        if let Err(e) = gpio(g, false) {
            eprintln!("oetd: lights: {e}");
        }
    }
    show(st);
}

fn show(st: &State) {
    let b = BITS.load(Ordering::SeqCst);
    let (w, i) = (b & 1, b >> 1 & 1);
    let t = |v| if v == 1 { "on" } else { "off" };
    publish(st, ID, &format!("{{\"white\":{w},\"ir\":{i}}}"), &format!("white {}\nir {}", t(w), t(i)));
}

/// `white 0|1` or `ir 0|1`.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    let mut w = value.split_whitespace();
    let (bit, g) = match w.next() {
        Some("white") => (1, WHITE),
        Some("ir") => (2, IR),
        _ => return Err("usage: white 0|1 | ir 0|1".into()),
    };
    let on = on_off(w.next().unwrap_or("")).ok_or("usage: white 0|1 | ir 0|1")?;
    gpio(g, on)?;
    if on { BITS.fetch_or(bit, Ordering::SeqCst) } else { BITS.fetch_and(!bit, Ordering::SeqCst) };
    show(st);
    Ok(())
}

pub fn toggle(which: &str, st: &Arc<State>) -> Result<(), String> {
    let bit = if which == "white" { 1 } else { 2 };
    let now = BITS.load(Ordering::SeqCst) & bit != 0;
    set(&format!("{which} {}", u8::from(!now)), st)
}
