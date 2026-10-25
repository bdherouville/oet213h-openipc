use super::{publish, rfid::{self, frame}};
use crate::state::State;
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

pub const ID: &str = "status-led";
const CYCLE: [&str; 3] = ["red", "green", "blue"];
static NEXT: AtomicUsize = AtomicUsize::new(0);


/// `red | green | blue | default`, frames from status-led.md.
pub fn command(colour: &str) -> Option<Vec<u8>> {
    Some(match colour {
        "red" => frame(0xF1, &[1]),
        "green" => frame(0xF1, &[2]),
        "blue" => frame(0xF1, &[3]),
        "default" => frame(0xF0, &[]),
        _ => return None,
    })
}


pub fn spawn(st: &Arc<State>) {
    publish(st, ID, "{\"color\":\"default\"}", "default");
}

pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    let c = value.trim();
    if c == "cycle" {
        return cycle(st);
    }
    rfid::send(&command(c).ok_or("usage: red | green | blue | default | cycle")?)?;
    publish(st, ID, &format!("{{\"color\":\"{c}\"}}"), c);
    Ok(())
}

/// Tile tap: red, green, blue, red...
pub fn cycle(st: &Arc<State>) -> Result<(), String> {
    set(CYCLE[NEXT.fetch_add(1, Ordering::Relaxed) % 3], st)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_match_spec() {
        assert_eq!(command("red").unwrap(), [0xFF, 0xF1, 1, 1, 0xF3]);
        assert_eq!(command("green").unwrap(), [0xFF, 0xF1, 1, 2, 0xF4]);
        assert_eq!(command("blue").unwrap(), [0xFF, 0xF1, 1, 3, 0xF5]);
        assert_eq!(command("default").unwrap(), [0xFF, 0xF0, 0, 0xF0]);
        assert!(command("pink").is_none());
    }
}
