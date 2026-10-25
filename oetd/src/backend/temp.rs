use super::{every, publish};
use crate::{ffi, state::State};
use std::sync::Arc;

pub const ID: &str = "temp";


/// T-sensor code (low 10 bits of 0x120300BC) to degrees C, as the vendor boot code does it
/// (cleanroom/sdk-cv500.md, T-sensor), clamped to the sensor's -40..125 range.
pub fn celsius(reg: u32) -> f64 {
    ((((reg & 0x3ff) as f64 - 136.0) * 1704.0 / 8192.0) - 40.0).clamp(-40.0, 125.0)
}

pub fn spawn(st: &Arc<State>) {
    let st = st.clone();
    every(3.0, move || match ffi::mem_read(0x120300BC) {
        Some(r) => {
            let c = celsius(r);
            publish(&st, ID, &format!("{{\"celsius\":{c:.1}}}"), &format!("{c:.1}C"));
        }
        None => st.set_tile(ID, "no /dev/mem"),
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn matches_measured_values() {
        // temp.md: 0x02150215 -> code 533/0x215; code 534 -> 46221 mC; 540 -> 47462 mC
        assert_eq!((super::celsius(534) * 10.0).round(), 428.0);
        assert_eq!((super::celsius(540) * 10.0).round(), 440.0);
        assert_eq!(super::celsius(0x02150215), super::celsius(0x215));
    }
}
