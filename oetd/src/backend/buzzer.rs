use super::rfid::frame;
pub const ID: &str = "buzzer";

/// One ~500 ms beep: `FF F3 01 01 F5`.
pub fn beep() -> Vec<u8> {
    frame(0xF3, &[1])
}

#[cfg(test)]
mod tests {
    #[test]
    fn beep_matches_spec() {
        assert_eq!(super::beep(), [0xFF, 0xF3, 1, 1, 0xF5]);
    }
}
