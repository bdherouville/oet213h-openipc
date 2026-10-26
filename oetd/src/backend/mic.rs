// MPP AI in a loop of 200 ms captures. ponytail: each capture reopens the codec (about 0.5 s with
// the ADC settle), so the meter updates at ~2 Hz; keep the device open if that is too slow.
use super::publish;
use crate::{ffi, state::State};
use std::{
    sync::{atomic::{AtomicU32, Ordering}, Arc},
    thread,
    time::Duration,
};

pub const ID: &str = "mic";
const CHUNK: usize = 9600;
static GAIN_DB: AtomicU32 = AtomicU32::new(20);

/// (rms, peak, dBFS) of a capture.
pub fn level(pcm: &[i16]) -> (f64, i16, f64) {
    let rms = (pcm.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / pcm.len().max(1) as f64).sqrt();
    let peak = pcm.iter().map(|s| s.saturating_abs()).max().unwrap_or(0);
    (rms, peak, 20.0 * (rms.max(1.0) / 32768.0).log10())
}

/// A meter of 12 cells for -60..0 dBFS.
pub fn bar(dbfs: f64) -> String {
    let n = ((dbfs + 60.0) / 5.0).clamp(0.0, 12.0) as usize;
    "#".repeat(n)
}

pub fn spawn(st: &Arc<State>) {
    st.set_tile(ID, "-");
    let st = st.clone();
    thread::spawn(move || loop {
        let mut pcm = vec![0i16; CHUNK];
        let ok = {
            let _mpp = ffi::MPP.lock().unwrap();
            ffi::ai_record(&mut pcm, GAIN_DB.load(Ordering::Relaxed))
        };
        if !ok {
            thread::sleep(Duration::from_secs(2));
            continue;
        }
        let (rms, peak, db) = level(&pcm);
        let json = format!("{{\"level_rms\":{rms:.1},\"peak\":{peak},\"dbfs\":{db:.1}}}");
        publish(&st, ID, &json, &format!("{db:.0} dBFS\n{}", bar(db)));
        thread::sleep(Duration::from_millis(50)); // lets a waiting speaker tone take the lock
    });
}

pub fn gain_db() -> u32 {
    GAIN_DB.load(Ordering::Relaxed)
}

/// `gain <db>`: the codec input gain, 0..=30.
pub fn set(value: &str, _: &Arc<State>) -> Result<(), String> {
    let g = value.strip_prefix("gain ").and_then(|v| v.trim().parse::<u32>().ok()).filter(|g| *g <= 30);
    GAIN_DB.store(g.ok_or("usage: gain <0..30>")?, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_of_a_sine() {
        let p = crate::backend::speaker::sine(1000.0, 4800);
        let (rms, peak, db) = level(&p);
        assert!((rms - 5657.0).abs() < 10.0 && peak == 8000, "{rms} {peak}");
        assert!((db + 15.3).abs() < 0.2, "{db}");
        assert_eq!(level(&[0; 8]).2.round(), -90.0);
        assert_eq!(bar(-90.0), "");
        assert_eq!(bar(0.0).len(), 12);
    }
}
