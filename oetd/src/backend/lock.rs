// GPIO3 (elec_lock): fail-closed lock relay with hard-capped pulse duration (200..=10000 ms).
use super::{gpio, publish};
use crate::state::State;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

pub const ID: &str = "lock";
const GPIO: u32 = 3;
const DEFAULT_PULSE_MS: u64 = 3000;
const MIN_PULSE_MS: u64 = 200;
const MAX_PULSE_MS: u64 = 10_000;
static GEN: AtomicU64 = AtomicU64::new(0); // bumped by every change, so a stale timer does nothing

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmd {
    Pulse(u64),
    Off,
}

/// Fail-closed at boot: forces GPIO3 low and publishes locked state.
pub fn spawn(st: &Arc<State>) {
    if let Err(e) = gpio(GPIO, false) {
        eprintln!("oetd: lock: {e}");
    }
    publish_locked(st);
}

fn publish_locked(st: &State) {
    publish(st, ID, "{\"unlocked\":false,\"pulse_ms\":0}", "locked");
}

fn parse_cmd(value: &str) -> Result<Cmd, String> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts.as_slice() {
        ["pulse"] => Ok(Cmd::Pulse(DEFAULT_PULSE_MS)),
        ["pulse", ms] => ms
            .parse::<u64>()
            .ok()
            .filter(|n| (MIN_PULSE_MS..=MAX_PULSE_MS).contains(n))
            .map(Cmd::Pulse)
            .ok_or_else(|| format!("pulse {ms}: expected {MIN_PULSE_MS}-{MAX_PULSE_MS} ms")),
        ["off"] => Ok(Cmd::Off),
        ["on"] => Err("indefinite on is refused for safety; usage: pulse [<200-10000>] | off".into()),
        _ => Err("usage: pulse [<200-10000>] | off".into()),
    }
}

/// `pulse`, `pulse <200-10000>`, or `off`. Indefinite `on` is refused.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    match parse_cmd(value)? {
        Cmd::Off => {
            GEN.fetch_add(1, Ordering::SeqCst);
            gpio(GPIO, false)?;
            publish_locked(st);
            Ok(())
        }
        Cmd::Pulse(ms) => {
            let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
            gpio(GPIO, true)?;
            publish(st, ID, &format!("{{\"unlocked\":true,\"pulse_ms\":{ms}}}"), &format!("open {ms}ms"));
            let st = st.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(ms));
                if GEN.load(Ordering::SeqCst) == gen {
                    let _ = gpio(GPIO, false);
                    publish_locked(&st);
                }
            });
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cmd_accepts_valid_pulses_and_off() {
        assert_eq!(parse_cmd("pulse"), Ok(Cmd::Pulse(3000)));
        assert_eq!(parse_cmd("  pulse  "), Ok(Cmd::Pulse(3000)));
        assert_eq!(parse_cmd("pulse 200"), Ok(Cmd::Pulse(200)));
        assert_eq!(parse_cmd("pulse 10000"), Ok(Cmd::Pulse(10_000)));
        assert_eq!(parse_cmd("off"), Ok(Cmd::Off));
    }

    #[test]
    fn parse_cmd_refuses_unsafe_and_out_of_range_values() {
        assert!(parse_cmd("pulse 199").unwrap_err().contains("200-10000"));
        assert!(parse_cmd("pulse 10001").unwrap_err().contains("200-10000"));
        assert!(parse_cmd("pulse 0").is_err());
        assert!(parse_cmd("pulse abc").is_err());
        assert!(parse_cmd("on").unwrap_err().contains("refused"));
        assert!(parse_cmd("bogus").is_err());
        assert!(parse_cmd("").is_err());
        assert!(parse_cmd("pulse 500 extra").is_err());
    }
}
