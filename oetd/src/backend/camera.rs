// The camera band on top of the screen: C side video.c (VI -> VPSS -> TDE -> fb1). `stream off`
// stops the sensor and the whole MPP pipeline; `stream on` brings it back.
use super::{on_off, publish};
use crate::{ffi, state::State};
use std::{
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    thread,
    time::{Duration, Instant},
};

pub const ID: &str = "camera";
static WANT: AtomicBool = AtomicBool::new(true);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn show(st: &State, streaming: bool, fps: f64) {
    let json = format!("{{\"streaming\":{streaming},\"fps\":{fps:.1},\"width\":1920,\"height\":1080}}");
    publish(st, ID, &json, &if streaming { format!("live\n{fps:.1} fps") } else { "paused".into() });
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
                    let _mpp = ffi::MPP.lock().unwrap();
                    ffi::video_start()
                };
                RUNNING.store(running, Ordering::SeqCst);
                mark = (Instant::now(), 0);
                if !running {
                    WANT.store(false, Ordering::SeqCst);
                    st.set_tile(ID, "start failed");
                }
            } else if !want && running {
                let _mpp = ffi::MPP.lock().unwrap();
                ffi::video_stop();
                running = false;
                RUNNING.store(false, Ordering::SeqCst);
                show(&st, false, 0.0);
            } else if running && mark.0.elapsed() >= Duration::from_secs(2) {
                let n = ffi::video_frames();
                show(&st, true, n.wrapping_sub(mark.1) as f64 / mark.0.elapsed().as_secs_f64());
                mark = (Instant::now(), n);
            }
        }
    });
}

/// `stream on|off`, or just `on|off`. `snapshot` is not built yet.
pub fn set(value: &str, _: &Arc<State>) -> Result<(), String> {
    let v = value.trim();
    let on = on_off(v.strip_prefix("stream ").unwrap_or(v)).ok_or("usage: stream on|off")?;
    WANT.store(on, Ordering::SeqCst);
    Ok(())
}

pub fn toggle(st: &Arc<State>) -> Result<(), String> {
    set(if WANT.load(Ordering::SeqCst) { "off" } else { "on" }, st)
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
