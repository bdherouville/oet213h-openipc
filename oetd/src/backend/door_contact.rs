// GPIO29 (door_contact): read-only door contact sensor, polled at 50 ms with 3-sample debounce.
use super::{every, gpio_in, gpio_read, publish, Debounce};
use crate::state::State;
use std::sync::Arc;

pub const ID: &str = "door-contact";
const GPIO: u32 = 29;
const POLL_SECS: f64 = 0.05;
const DEBOUNCE_SAMPLES: u8 = 3;

fn publish_state(st: &State, open: bool) {
    publish(st, ID, &format!("{{\"open\":{open}}}"), if open { "open" } else { "closed" });
}

pub fn spawn(st: &Arc<State>) {
    if gpio_in(GPIO).is_err() {
        // Host without /sys/class/gpio: publish default closed state and stay idle.
        publish_state(st, false);
        return;
    }
    let init = gpio_read(GPIO).unwrap_or(false);
    publish_state(st, init);
    let mut deb = Debounce::new(init, DEBOUNCE_SAMPLES);
    let st = st.clone();
    every(POLL_SECS, move || {
        if let Some(raw) = gpio_read(GPIO) {
            if let Some(open) = deb.push(raw) {
                publish_state(&st, open);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_requires_three_consecutive_samples() {
        let mut d = Debounce::new(false, DEBOUNCE_SAMPLES);
        assert!(!d.state());
        // Single and double glitches are ignored.
        assert_eq!(d.push(true), None);
        assert_eq!(d.push(true), None);
        assert_eq!(d.push(false), None);
        assert!(!d.state());
        // Three consecutive highs transition to open.
        assert_eq!(d.push(true), None);
        assert_eq!(d.push(true), None);
        assert_eq!(d.push(true), Some(true));
        assert!(d.state());
        // Steady high emits nothing.
        assert_eq!(d.push(true), None);
        // Three consecutive lows transition back to closed.
        assert_eq!(d.push(false), None);
        assert_eq!(d.push(false), None);
        assert_eq!(d.push(false), Some(false));
        assert!(!d.state());
    }
}
