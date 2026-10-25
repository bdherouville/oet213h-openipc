// The system clock; `valid` is false while the year is before 2026 (an unset clock).
use super::{every, publish, unix_now};
use crate::state::State;
use std::{process::Command, sync::Arc};

pub const ID: &str = "rtc";

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn iso(secs: u64) -> String {
    let (y, m, d) = civil((secs / 86400) as i64);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600 % 24, secs / 60 % 60, secs % 60)
}

pub fn spawn(st: &Arc<State>) {
    let st = st.clone();
    every(10.0, move || {
        let t = iso(unix_now());
        let valid = t.as_str() >= "2026";
        let tile = if valid { format!("{}\n{}", &t[11..16], &t[..10]) } else { "not set".into() };
        publish(&st, ID, &format!("{{\"time\":\"{t}\",\"valid\":{valid}}}"), &tile);
    });
}

/// `<YYYY-MM-DDTHH:MM:SSZ>` sets the system clock, then the RTC chip.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    let v = value.trim().trim_matches('"');
    let b = v.as_bytes();
    let shape = b.len() == 20 && b[19] == b'Z' && b[10] == b'T' && b[4] == b'-' && b[7] == b'-' && b[13] == b':' && b[16] == b':';
    if !shape || !v[..19].bytes().enumerate().all(|(i, c)| [4, 7, 10, 13, 16].contains(&i) || c.is_ascii_digit()) {
        return Err("usage: 2026-10-25T10:01:44Z".into());
    }
    let ok = |c: &mut Command| c.status().is_ok_and(|s| s.success());
    if !ok(Command::new("date").args(["-u", "-s", &format!("{} {}", &v[..10], &v[11..19])])) {
        return Err("date -u -s failed".into());
    }
    if !ok(Command::new("hwclock").args(["-u", "-w"])) {
        return Err("clock set, hwclock -w failed".into());
    }
    let t = iso(unix_now());
    publish(st, ID, &format!("{{\"time\":\"{t}\",\"valid\":{}}}", t.as_str() >= "2026"), &format!("{}\n{}", &t[11..16], &t[..10]));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_from_unix() {
        assert_eq!(super::iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::iso(1_761_386_504), "2025-10-25T10:01:44Z");
        assert_eq!(super::iso(1_782_345_600), "2026-06-25T00:00:00Z");
        assert_eq!(super::iso(951_782_400), "2000-02-29T00:00:00Z");
    }
}
