// The camera band on top of the screen: C side video.c (VI -> VPSS -> TDE -> fb1). `stream off`
// stops the sensor and the whole MPP pipeline; `stream on` brings it back.
use super::{on_off, publish};
use crate::{ffi, state::State};
use std::{
    sync::{atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub const ID: &str = "camera";
static WANT: AtomicBool = AtomicBool::new(true);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Mains anti-flicker, 50 or 60 Hz, 0 = off. Starts at cam.c's OET_MAINS_HZ.
static HZ: AtomicU8 = AtomicU8::new(50);
/// Last measured fps ×10, so a tap can redraw the tile at once instead of at the next 2 s tick.
static FPS10: AtomicU32 = AtomicU32::new(0);
/// Guards the ISP against a concurrent start/stop. Not MPP: the mic holds that one almost all the time,
/// and taps queued behind it applied out of order.
static ISP: Mutex<()> = Mutex::new(());

fn show(st: &State, streaming: bool, fps: f64) {
    FPS10.store((fps * 10.0) as u32, Ordering::SeqCst);
    let hz = HZ.load(Ordering::SeqCst);
    let json = format!("{{\"streaming\":{streaming},\"fps\":{fps:.1},\"width\":1920,\"height\":1080,\"antiflicker\":{hz}}}");
    let filter = if hz == 0 { "flicker off".to_string() } else { format!("{hz}Hz") };
    publish(st, ID, &json, &if streaming { format!("{fps:.0}fps\n{filter}") } else { format!("paused\n{filter}") });
}

/// Applies the latest HZ, whatever value the caller was started for, so late taps cannot win.
fn apply() -> Result<(), String> {
    let _isp = ISP.lock().unwrap();
    if !RUNNING.load(Ordering::SeqCst) {
        return Ok(()); // applied at the next start
    }
    if ffi::antiflicker(HZ.load(Ordering::SeqCst)) { Ok(()) } else { Err("anti-flicker refused by the ISP".into()) }
}

pub fn spawn(st: &Arc<State>) {
    show(st, false, 0.0);
    let st = st.clone();
    thread::spawn(move || {
        let (mut running, mut mark) = (false, (Instant::now(), 0u32));
        loop {
            thread::sleep(Duration::from_millis(500));
            let want = WANT.load(Ordering::SeqCst);
            if want && !running {
                running = {
                    let (_mpp, _isp) = (ffi::MPP.lock().unwrap(), ISP.lock().unwrap());
                    ffi::video_start()
                };
                RUNNING.store(running, Ordering::SeqCst);
                if running && HZ.load(Ordering::SeqCst) != 50 {
                    let _ = apply(); // cam.c starts at 50 Hz
                }
                mark = (Instant::now(), 0);
                if !running {
                    WANT.store(false, Ordering::SeqCst);
                    st.set_tile(ID, "start failed");
                }
            } else if !want && running {
                let (_mpp, _isp) = (ffi::MPP.lock().unwrap(), ISP.lock().unwrap());
                RUNNING.store(false, Ordering::SeqCst);
                ffi::video_stop();
                running = false;
                show(&st, false, 0.0);
            } else if running && mark.0.elapsed() >= Duration::from_secs(2) {
                let n = ffi::video_frames();
                show(&st, true, n.wrapping_sub(mark.1) as f64 / mark.0.elapsed().as_secs_f64());
                mark = (Instant::now(), n);
            }
        }
    });
}

/// `stream on|off` (or just `on|off`), `antiflicker 50|60|off|cycle`. `snapshot` is not built yet.
pub fn set(value: &str, st: &Arc<State>) -> Result<(), String> {
    let v = value.trim();
    if v == "antiflicker cycle" {
        return cycle_antiflicker(st);
    }
    if let Some(a) = v.strip_prefix("antiflicker ") {
        let hz = match a.trim() { "50" => 50, "60" => 60, "off" | "0" => 0, _ => return Err("usage: antiflicker 50|60|off|cycle".into()) };
        HZ.store(hz, Ordering::SeqCst);
        let r = apply();
        show(st, RUNNING.load(Ordering::SeqCst), FPS10.load(Ordering::SeqCst) as f64 / 10.0);
        return r;
    }
    let on = on_off(v.strip_prefix("stream ").unwrap_or(v)).ok_or("usage: stream on|off")?;
    WANT.store(on, Ordering::SeqCst);
    Ok(())
}

/// The tile tap: 50 Hz -> 60 Hz -> off -> 50 Hz. Pausing stays on the API (`set camera off`).
pub fn cycle_antiflicker(st: &Arc<State>) -> Result<(), String> {
    let next = match HZ.load(Ordering::SeqCst) { 50 => "60", 60 => "off", _ => "50" };
    set(&format!("antiflicker {next}"), st)
}

/// Stops the sensor and the MPP pipeline and waits for it: killing the process with VI running
/// panics the kernel (seen on the board).
pub fn shutdown() {
    WANT.store(false, Ordering::SeqCst);
    for _ in 0..100 {
        if !RUNNING.load(Ordering::SeqCst) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Abort path: like `shutdown`, but on the faulting thread, so it only waits `limit` for the locks.
/// True once the pipeline is stopped.
fn abort_stop(limit: Duration, stop: impl FnOnce()) -> bool {
    WANT.store(false, Ordering::SeqCst);
    let end = Instant::now() + limit;
    loop {
        if let (Ok(_mpp), Ok(_isp)) = (ffi::MPP.try_lock(), ISP.try_lock()) {
            if RUNNING.swap(false, Ordering::SeqCst) {
                stop();
            }
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn shutdown_abort() -> bool {
    abort_stop(Duration::from_secs(2), ffi::video_stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abort_stop_busy_then_free() {
        let held = ffi::MPP.lock().unwrap();
        assert!(!abort_stop(Duration::from_millis(50), || {}));
        drop(held);
        RUNNING.store(true, Ordering::SeqCst);
        let mut stopped = false;
        assert!(abort_stop(Duration::from_millis(50), || stopped = true) && stopped);
    }
}
