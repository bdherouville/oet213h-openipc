use super::rfid::frame;
pub const ID: &str = "status-led";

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
