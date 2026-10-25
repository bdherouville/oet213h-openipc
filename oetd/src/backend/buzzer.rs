use super::{publish, rfid::{self, frame, hms}, unix_now};
use crate::state::State;
use std::sync::Arc;

pub const ID: &str = "buzzer";


/// One ~500 ms beep: `FF F3 01 01 F5`.
pub fn beep() -> Vec<u8> {
    frame(0xF3, &[1])
}

pub fn spawn(st: &Arc<State>) {
    st.set_tile(ID, "-");
}

/// `beep`; the MCU reports nothing, so the state is the time we sent it.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    if value.trim() != "beep" {
        return Err("usage: beep".into());
    }
    rfid::send(&beep())?;
    let now = unix_now();
    publish(st, ID, &format!("{{\"last_beep\":{now}}}"), &format!("beep\n{}", hms(now)));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn beep_matches_spec() {
        assert_eq!(super::beep(), [0xFF, 0xF3, 1, 1, 0xF5]);
    }
}
