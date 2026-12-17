// GPIO38 (button_open): read-only exit button input, polled at 50 ms with 3-sample debounce.
use super::{every, gpio_in, gpio_read, publish, Debounce};
use crate::state::State;
use std::sync::Arc;

pub const ID: &str = "button-open";
const GPIO: u32 = 38;
const POLL_SECS: f64 = 0.05;
const DEBOUNCE_SAMPLES: u8 = 3;

struct ButtonTracker {
    debounce: Debounce,
    count: u64,
}

impl ButtonTracker {
    const fn new(initial: bool) -> Self {
        Self { debounce: Debounce::new(initial, DEBOUNCE_SAMPLES), count: 0 }
    }

    fn sample(&mut self, raw: bool) -> Option<(bool, u64)> {
        let pressed = self.debounce.push(raw)?;
        if pressed {
            self.count += 1;
        }
        Some((pressed, self.count))
    }
}

fn publish_state(st: &State, pressed: bool, count: u64) {
    let tile = if pressed {
        format!("pressed\n#{count}")
    } else if count > 0 {
        format!("idle\n#{count}")
    } else {
        "idle".into()
    };
    publish(st, ID, &format!("{{\"pressed\":{pressed},\"count\":{count}}}"), &tile);
}

pub fn spawn(st: &Arc<State>) {
    if gpio_in(GPIO).is_err() {
        // Host without /sys/class/gpio: publish default idle state and stay idle.
        publish_state(st, false, 0);
        return;
    }
    let init = gpio_read(GPIO).unwrap_or(false);
    publish_state(st, init, 0);
    let mut tracker = ButtonTracker::new(init);
    let st = st.clone();
    every(POLL_SECS, move || {
        if let Some(raw) = gpio_read(GPIO) {
            if let Some((pressed, count)) = tracker.sample(raw) {
                publish_state(&st, pressed, count);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_debounce_and_rising_edge_counter() {
        let mut t = ButtonTracker::new(false);
        // Noise spikes do not trigger a press or increment count.
        assert_eq!(t.sample(true), None);
        assert_eq!(t.sample(true), None);
        assert_eq!(t.sample(false), None);
        assert_eq!(t.count, 0);
        // Rising edge after 3 samples increments count to 1.
        assert_eq!(t.sample(true), None);
        assert_eq!(t.sample(true), None);
        assert_eq!(t.sample(true), Some((true, 1)));
        // Holding pressed emits nothing.
        assert_eq!(t.sample(true), None);
        // Falling edge after 3 samples preserves count = 1.
        assert_eq!(t.sample(false), None);
        assert_eq!(t.sample(false), None);
        assert_eq!(t.sample(false), Some((false, 1)));
        // Second press increments count to 2.
        assert_eq!(t.sample(true), None);
        assert_eq!(t.sample(true), None);
        assert_eq!(t.sample(true), Some((true, 2)));
    }
}
