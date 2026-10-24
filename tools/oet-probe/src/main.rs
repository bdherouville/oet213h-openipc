//! oet-probe: L1 smoke tests run on the OET-213H itself (docs/spec/peripherals/*.md).
//!
//!   oet-probe fb            colour bars on /dev/fb1 (check them by eye)
//!   oet-probe tone [db]     1 kHz for 2 s through the speaker (amp on GPIO50)
//!   oet-probe mic  [db]     record 2 s, print RMS and peak
//!   oet-probe camera        SC2310 ID, MIPI RX, VI, sensor mode, one RAW12 frame, SDK AE/AWB, 10 s of NV21,
//!                           frame-rate readbacks, stats, stop
//!   oet-probe camera --fixed  the same through the reference path with fixed AE/AWB (the earlier behaviour)
//!   oet-probe camera2 [--lanes01]  second sensor (SC2232): clock, pads, MIPI RX1, VI dev 1 / pipe 2, one RAW10 frame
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

/// Mean, min, max of a packed RAW12 frame: two pixels per three bytes, least significant bits first.
// ponytail: the LSB-first packing is assumed, not read from the SDK; min/max/mean stay sane either way.
fn raw12_stats(data: &[u8], width: usize, height: usize, stride: usize) -> (f64, u16, u16) {
    let (mut sum, mut lo, mut hi) = (0u64, u16::MAX, 0u16);
    for row in data.chunks(stride).take(height) {
        for p in row[..width * 3 / 2].chunks_exact(3) {
            for v in [p[0] as u16 | (p[1] as u16 & 0xf) << 8, (p[1] >> 4) as u16 | (p[2] as u16) << 4] {
                sum += v as u64;
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    (sum as f64 / (width * height).max(1) as f64, lo, hi)
}

/// Mean, min, max of a packed RAW10 frame: four pixels per five bytes, least significant bits first.
// ponytail: same LSB-first assumption as raw12_stats; min/max/mean stay sane either way.
fn raw10_stats(data: &[u8], width: usize, height: usize, stride: usize) -> (f64, u16, u16) {
    let (mut sum, mut lo, mut hi) = (0u64, u16::MAX, 0u16);
    for row in data.chunks(stride).take(height) {
        for p in row[..width * 5 / 4].chunks_exact(5) {
            let bits = u64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], 0, 0, 0]);
            for i in 0..4 {
                let v = (bits >> (10 * i) & 0x3ff) as u16;
                sum += v as u64;
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    (sum as f64 / (width * height).max(1) as f64, lo, hi)
}

#[cfg(target_arch = "arm")]
extern "C" {
    fn oet_camera_main(argc: i32, argv: *const *const std::ffi::c_char) -> i32;
    fn oet_camera_auto() -> i32;
    fn oet_camera2(lanes01: i32) -> i32;
    fn oet_crg_report() -> i32;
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

/// Runs one capture in a fresh directory (the C side creates its files with O_EXCL) and returns
/// the RAW frame it saved. A kept NV21 frame goes next to that directory for a human check.
#[cfg(target_arch = "arm")]
fn capture(name: &str, raw_name: &str, run: impl FnOnce() -> i32) -> Result<Vec<u8>, String> {
    let dir = env::temp_dir().join(format!("oet-probe-{name}-{}", std::process::id()));
    fs::create_dir(&dir).and_then(|_| env::set_current_dir(&dir)).map_err(|e| format!("{}: {e}", dir.display()))?;
    let rc = run();
    let raw = fs::read(raw_name);
    let _ = fs::remove_file(raw_name);
    let kept = dir.with_file_name(format!("oet-{name}.nv21"));
    if fs::rename("frame.nv21", &kept).is_ok() {
        println!("OET_PROBE_CAMERA_NV21 {}", kept.display());
    }
    let _ = fs::remove_dir(&dir);
    if rc != 0 {
        return Err(format!("{name} sequence rc={rc}"));
    }
    raw.map_err(|e| format!("{raw_name}: {e}"))
}

/// camera: csrc/cam.c with the SDK AE/AWB. camera --fixed: the reference sequence, unchanged.
#[cfg(target_arch = "arm")]
fn camera(fixed: bool) -> Result<(), String> {
    let raw = if fixed {
        unsafe { oet_crg_report() };
        let args = [c"camera".as_ptr(), c"--mode-trial".as_ptr(), std::ptr::null()];
        capture("camera", "frame.raw", || unsafe { oet_camera_main(2, args.as_ptr()) })?
    } else {
        capture("camera", "frame.raw", || unsafe { oet_camera_auto() })?
    };
    // Both paths save a 1920x1080 RAW12 uncompressed frame; the stride is what is left.
    let (w, h) = (1920, 1080);
    let (mean, min, max) = raw12_stats(&raw, w, h, raw.len() / h);
    println!("OET_PROBE_CAMERA width={w} height={h} bits=12 stride={} mean={mean:.1} min={min} max={max} ae={}",
        raw.len() / h, if fixed { "fixed" } else { "sdk" });
    Ok(())
}

#[cfg(target_arch = "arm")]
fn camera2(lanes01: bool) -> Result<(), String> {
    let raw = capture("camera2", "frame2.raw", || unsafe { oet_camera2(lanes01 as i32) })?;
    let (w, h) = (1920, 1080);
    let (mean, min, max) = raw10_stats(&raw, w, h, raw.len() / h);
    println!("OET_PROBE_CAMERA2 width={w} height={h} bits=10 stride={} lanes={} mean={mean:.1} min={min} max={max}",
        raw.len() / h, if lanes01 { "0,1" } else { "1,3" });
    Ok(())
}

#[cfg(not(target_arch = "arm"))]
fn camera(_: bool) -> Result<(), String> {
    Err("camera runs on the board only".into())
}

#[cfg(not(target_arch = "arm"))]
fn camera2(_: bool) -> Result<(), String> {
    Err("camera2 runs on the board only".into())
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
        Some("camera") if args.len() == 1 => camera(false),
        Some("camera") if args.len() == 2 && args[1] == "--fixed" => camera(true),
        Some("camera2") if args.len() == 1 => camera2(false),
        Some("camera2") if args.len() == 2 && args[1] == "--lanes01" => camera2(true),
        _ => Err("usage: oet-probe fb | tone [volume_db] | mic [input_db] | camera [--fixed] | camera2 [--lanes01]".into()),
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

    #[test]
    fn raw12_unpacks_two_pixels_per_three_bytes() {
        // Pixels 0x123, 0xabc, then 0x000, 0xfff; a seventh byte of stride padding is ignored.
        let row = [0x23, 0xc1, 0xab, 0x00, 0xf0, 0xff, 0xee];
        let frame = [row, row].concat();
        let (mean, min, max) = raw12_stats(&frame, 4, 2, row.len());
        assert_eq!((min, max), (0, 0xfff));
        assert_eq!(mean, (0x123 + 0xabc + 0xfff) as f64 / 4.0);
    }

    #[test]
    fn raw10_unpacks_four_pixels_per_five_bytes() {
        // Pixels 0x3ff, 0x000, 0x155, 0x2aa packed LSB first, then one byte of stride padding.
        let bits: u64 = 0x3ff | 0x155 << 20 | 0x2aa << 30;
        let mut row = bits.to_le_bytes()[..5].to_vec();
        row.push(0xee);
        let frame = [row.clone(), row.clone()].concat();
        let (mean, min, max) = raw10_stats(&frame, 4, 2, row.len());
        assert_eq!((min, max), (0, 0x3ff));
        assert_eq!(mean, (0x3ff + 0x155 + 0x2aa) as f64 / 4.0);
    }
}
