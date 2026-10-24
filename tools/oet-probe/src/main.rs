//! oet-probe: L1 smoke tests run on the OET-213H itself (docs/spec/peripherals/*.md).
//!
//!   oet-probe fb            colour bars on /dev/fb1 (check them by eye)
//!   oet-probe tone [db]     1 kHz for 2 s through the speaker (amp on GPIO50)
//!   oet-probe mic  [db]     record 2 s, print RMS and peak
use std::{env, fs, thread, time::Duration};

const RATE: usize = 48_000;

fn sys(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_default().trim().to_string()
}

/// Eight vertical ARGB1555 bars (alpha bit set): white, yellow, cyan, green, magenta, red, blue, black.
fn bars(w: usize, h: usize) -> Vec<u16> {
    const C: [u16; 8] = [0xffff, 0xffe0, 0x83ff, 0x83e0, 0xfc1f, 0xfc00, 0x801f, 0x8000];
    (0..w * h).map(|i| C[(i % w) * 8 / w]).collect()
}

fn sine(hz: f64, samples: usize, amplitude: f64) -> Vec<i16> {
    (0..samples).map(|n| (amplitude * (2.0 * std::f64::consts::PI * hz * n as f64 / RATE as f64).sin()) as i16).collect()
}

fn level(pcm: &[i16]) -> (f64, u16) {
    let energy: f64 = pcm.iter().map(|&s| (s as f64) * (s as f64)).sum();
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    ((energy / pcm.len().max(1) as f64).sqrt(), peak)
}

fn fb() -> Result<(), String> {
    let size = sys("/sys/class/graphics/fb1/virtual_size");
    let (w, h) = size.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).ok_or("fb1: no virtual_size")?;
    let stride: usize = sys("/sys/class/graphics/fb1/stride").parse().map_err(|_| "fb1: no stride")?;
    let bpp = sys("/sys/class/graphics/fb1/bits_per_pixel");
    // virtual_size counts both buffers (frames=2); fill them all so whichever is scanned out shows the bars.
    let px = bars(w, h);
    let mut out = vec![0u8; stride * h];
    for y in 0..h {
        for x in 0..w {
            out[y * stride + 2 * x..y * stride + 2 * x + 2].copy_from_slice(&px[y * w + x].to_le_bytes());
        }
    }
    fs::write("/dev/fb1", &out).map_err(|e| format!("/dev/fb1: {e}"))?;
    println!("OET_PROBE_FB fb1 virtual={w}x{h} stride={stride} bpp={bpp} bytes={} bars=8", out.len());
    Ok(())
}

/// GPIO50 drives the speaker amplifier, active high (speaker_gpio.h: direction low, wait ≥25.1 ms, value 1).
fn amp(on: bool) -> Result<(), String> {
    let g = "/sys/class/gpio/gpio50";
    if on {
        if !fs::metadata(g).is_ok() {
            fs::write("/sys/class/gpio/export", "50").map_err(|e| format!("export 50: {e}"))?;
        }
        fs::write(format!("{g}/direction"), "low").map_err(|e| format!("gpio50 direction: {e}"))?;
        thread::sleep(Duration::from_millis(26));
    }
    fs::write(format!("{g}/value"), if on { "1" } else { "0" }).map_err(|e| format!("gpio50 value: {e}"))?;
    println!("OET_PROBE_AMP gpio50={}", sys(&format!("{g}/value")));
    Ok(())
}

#[cfg(target_arch = "arm")]
extern "C" {
    fn oet_ao_play(pcm: *const i16, samples: u32, volume_db: i32) -> i32;
    fn oet_ai_record(pcm: *mut i16, samples: u32, input_db: u32) -> i32;
}

#[cfg(target_arch = "arm")]
fn tone(db: i32) -> Result<(), String> {
    let pcm = sine(1000.0, 2 * RATE, 8000.0);
    amp(true)?;
    let rc = unsafe { oet_ao_play(pcm.as_ptr(), pcm.len() as u32, db) };
    amp(false)?;
    if rc != 0 {
        return Err("AO playback failed".into());
    }
    println!("OET_PROBE_TONE hz=1000 seconds=2 volume_db={db} samples={}", pcm.len());
    Ok(())
}

#[cfg(target_arch = "arm")]
fn mic(db: u32) -> Result<(), String> {
    let mut pcm = vec![0i16; 2 * RATE];
    if unsafe { oet_ai_record(pcm.as_mut_ptr(), pcm.len() as u32, db) } != 0 {
        return Err("AI capture failed".into());
    }
    let (rms, peak) = level(&pcm);
    println!("OET_PROBE_MIC seconds=2 input_db={db} rms={rms:.1} peak={peak}");
    Ok(())
}

#[cfg(not(target_arch = "arm"))]
fn tone(_: i32) -> Result<(), String> {
    Err("tone runs on the board only".into())
}

#[cfg(not(target_arch = "arm"))]
fn mic(_: u32) -> Result<(), String> {
    Err("mic runs on the board only".into())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let num = |d: i64| args.get(1).and_then(|s| s.parse().ok()).unwrap_or(d);
    let result = match args.first().map(String::as_str) {
        Some("fb") => fb(),
        Some("tone") => tone(num(0) as i32),
        Some("mic") => mic(num(20) as u32),
        _ => Err("usage: oet-probe fb | tone [volume_db] | mic [input_db]".into()),
    };
    if let Err(e) = result {
        eprintln!("OET_PROBE_FAILED {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_cover_the_width_in_eight_steps() {
        let px = bars(600, 2);
        assert_eq!(px[0], 0xffff);
        assert_eq!(px[599], 0x8000);
        assert_eq!(px[600], 0xffff); // second row starts again at white
        assert!(px.iter().all(|p| p & 0x8000 != 0)); // opaque
    }

    #[test]
    fn sine_level_is_amplitude_over_sqrt2() {
        let pcm = sine(1000.0, RATE, 8000.0);
        let (rms, peak) = level(&pcm);
        assert!((rms - 8000.0 / 2f64.sqrt()).abs() < 5.0, "{rms}");
        assert!((7990..=8000).contains(&peak));
        assert_eq!(level(&[0; 10]), (0.0, 0));
    }
}
