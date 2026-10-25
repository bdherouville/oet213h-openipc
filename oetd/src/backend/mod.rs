// One module per peripheral, keyed by the `oetd id` of INDEX.md.
use crate::{api::value_json, state::State};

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

pub const IDS: [&str; 15] = [
    display::ID, camera::ID, touch::ID, rfid::ID, status_led::ID, buzzer::ID, speaker::ID, mic::ID,
    lights::ID, backlight::ID, network::ID, usb::ID, rtc::ID, storage::ID, temp::ID,
];

pub fn has(id: &str) -> bool {
    IDS.contains(&id)
}

/// Stubs just record the value; real backends act on it here.
pub fn set(id: &str, value: &str, st: &State) -> Result<(), String> {
    if !has(id) {
        return Err(format!("no backend for {id}"));
    }
    st.set(id, &value_json(value));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_spec_id_has_a_backend() {
        for s in crate::spec::SPEC {
            assert!(super::has(s.0), "no backend for {}", s.0);
        }
    }
}
