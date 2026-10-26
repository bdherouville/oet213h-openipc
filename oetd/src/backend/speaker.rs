// Amplifier GPIO50 (active high, direction low first, >= 25.1 ms before enabling) plus MPP AO.
use super::publish;
use crate::{ffi, state::State};
use std::{
    sync::{atomic::{AtomicI32, Ordering}, Arc},
    thread,
    time::Duration,
};

pub const ID: &str = "speaker";
const RATE: usize = 48000;
const AMPLITUDE: f64 = 8000.0;
static VOLUME: AtomicI32 = AtomicI32::new(0);

pub fn sine(hz: f64, samples: usize) -> Vec<i16> {
    (0..samples).map(|i| (AMPLITUDE * (2.0 * std::f64::consts::PI * hz * i as f64 / RATE as f64).sin()) as i16).collect()
}

fn show(st: &State, amp: bool, level: u32) {
    let v = VOLUME.load(Ordering::Relaxed);
    let json = format!("{{\"amp\":{amp},\"volume_db\":{v},\"level\":{level}}}");
    publish(st, ID, &json, &format!("{}\nvol {v}dB", if amp { "playing" } else { "idle" }));
}

pub fn spawn(st: &Arc<State>) {
    show(st, false, 0);
}

/// `tone <hz> <ms>` or `volume <db>`. PCM playback is `stream pcm` on the socket.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    let mut w = value.split_whitespace();
    let mut num = || w.next().and_then(|s| s.parse::<i64>().ok());
    match value.split_whitespace().next() {
        Some("volume") => {
            num();
            VOLUME.store(num().ok_or("usage: volume <db>")?.clamp(-121, 6) as i32, Ordering::Relaxed);
            show(st, false, 0);
            Ok(())
        }
        Some("tone") => {
            num();
            let (hz, ms) = (num().ok_or("usage: tone <hz> <ms>")?, num().ok_or("usage: tone <hz> <ms>")?);
            if !(20..=20000).contains(&hz) || !(1..=5000).contains(&ms) {
                return Err("tone: 20..20000 Hz, 1..5000 ms".into());
            }
            tone(hz as f64, ms as usize, st)
        }
        _ => Err("usage: tone <hz> <ms> | volume <db>".into()),
    }
}

pub fn volume_db() -> i32 {
    VOLUME.load(Ordering::Relaxed)
}

/// The amplifier around a playback, with MPP held by the caller: low first, then high after 30 ms.
pub fn amp(on: bool, st: &State, level: u32) -> Result<(), String> {
    super::gpio(50, false)?;
    if on {
        thread::sleep(Duration::from_millis(30));
        super::gpio(50, true)?;
    }
    show(st, on, level);
    Ok(())
}

fn tone(hz: f64, ms: usize, st: &State) -> Result<(), String> {
    let pcm = sine(hz, RATE * ms / 1000);
    let _mpp = ffi::MPP.lock().unwrap();
    amp(true, st, (AMPLITUDE / 2f64.sqrt()) as u32)?;
    let ok = ffi::ao_play(&pcm, volume_db());
    amp(false, st, 0)?;
    if ok { Ok(()) } else { Err("AO playback failed".into()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sine_has_the_requested_amplitude() {
        let p = super::sine(1000.0, 480);
        assert_eq!(p[0], 0);
        assert!((p[12] as i32 - 8000).abs() < 2, "{}", p[12]); // quarter period of 1 kHz at 48 kHz
    }
}
