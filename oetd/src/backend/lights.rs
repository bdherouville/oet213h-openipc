// GPIO54/55 (lights.md): pads 0x111F0024/28 must read 0x600 (GPIO function) first.
// GPIO55 = white, GPIO54 = ir: the user saw the "ir" toggle switch the white LEDs with 54/55 the other way (2026-10-25).
use super::{gpio, on_off, publish};
use crate::{ffi, state::State};
use std::sync::{atomic::{AtomicU8, Ordering}, Arc};

pub const ID: &str = "lights";
const WHITE: u32 = 55;
const IR: u32 = 54;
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
    let text = ["off", "white", "ir", "both"][(w | i << 1) as usize]; // one word: the side tile is 131 px
    publish(st, ID, &format!("{{\"white\":{w},\"ir\":{i}}}"), text);
}

/// `white 0|1`, `ir 0|1` or `cycle`.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    if value.trim() == "cycle" {
        return cycle(st);
    }
    let mut w = value.split_whitespace();
    let (bit, g) = match w.next() {
        Some("white") => (1, WHITE),
        Some("ir") => (2, IR),
        _ => return Err("usage: white 0|1 | ir 0|1 | cycle".into()),
    };
    let on = on_off(w.next().unwrap_or("")).ok_or("usage: white 0|1 | ir 0|1 | cycle")?;
    gpio(g, on)?;
    if on { BITS.fetch_or(bit, Ordering::SeqCst) } else { BITS.fetch_and(!bit, Ordering::SeqCst) };
    show(st);
    Ok(())
}

/// One tap: off -> white -> ir -> white+ir -> off. A split tile was too narrow to hit reliably.
pub fn cycle(st: &Arc<State>) -> Result<(), String> {
    let next = match BITS.load(Ordering::SeqCst) & 3 { 0 => 1, 1 => 2, 2 => 3, _ => 0 };
    set(&format!("white {}", next & 1), st)?;
    set(&format!("ir {}", next >> 1), st)
}
