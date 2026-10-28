// Owns /dev/fb1 outside the camera band: draws the current layout from the state of the other backends.
use super::publish;
use crate::{
    layout::{self, Kind, Layout},
    state::State,
    ui,
};
use std::{
    fs::OpenOptions,
    os::unix::fs::FileExt,
    sync::{atomic::{AtomicU32, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub const ID: &str = "display";
/// Screen tests asked for (tap or `set display test`); the draw loop runs each one.
static ASKED: AtomicU32 = AtomicU32::new(0);
/// The widget tapped last, and when: a button shows the highlight for FLASH.
static TAPPED: Mutex<Option<(usize, Instant)>> = Mutex::new(None);
const FLASH: Duration = Duration::from_millis(150);
const RECENT: Duration = Duration::from_millis(1500);

pub fn flash(i: usize) {
    *TAPPED.lock().unwrap() = Some((i, Instant::now()));
}

/// Everything a redraw depends on, so the loop redraws only on change.
type Inputs = (Vec<(String, bool)>, Option<usize>, Option<String>, layout::Ctx);
fn inputs(st: &State, l: &Layout) -> Inputs {
    let vals = l.widgets.iter().filter_map(|w| match &w.kind {
        Kind::Tile { id, .. } => Some((st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < RECENT))),
        Kind::Value { id, .. } => Some((st.get(id).unwrap_or_default(), false)),
        _ => None,
    });
    let flash = TAPPED.lock().unwrap().filter(|t| t.1.elapsed() < FLASH).map(|t| t.0);
    (vals.collect(), flash, layout::notice(), layout::ctx(l))
}

fn show(st: &State, tests: u32) {
    publish(st, ID, &format!("{{\"width\":600,\"height\":1024,\"format\":\"argb1555\",\"tests\":{tests}}}"), &format!("600x1024\ntests {tests}"));
}

/// `test`: the tile area goes white for 1.5 s, then the tiles come back.
pub fn set(value: &str, _: &Arc<State>) -> Result<(), String> {
    if value.trim() != "test" {
        return Err("usage: test".into());
    }
    ASKED.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

pub fn spawn(st: &Arc<State>) {
    show(st, 0);
    let Ok(fb) = OpenOptions::new().write(true).open("/dev/fb1") else {
        eprintln!("oetd: cannot open /dev/fb1");
        return;
    };
    let st = st.clone();
    thread::spawn(move || {
        // The video region is never written here (the camera owns it).
        let mut px = vec![0x8000u16; ui::W * ui::H];
        let mut last = None;
        let mut done = 0;
        let mut drawn = None; // (layout gen, page) last announced

        loop {
            let (gen, l) = layout::current();
            if ASKED.load(Ordering::SeqCst) != done {
                done = ASKED.load(Ordering::SeqCst);
                write(&fb, &vec![0xffffu16; ui::W * ui::H], &l);
                thread::sleep(Duration::from_millis(1500));
                show(&st, done);
                last = None; // forces the redraw below
            }
            let now = (gen, inputs(&st, &l));
            if last.as_ref() != Some(&now) {
                let tile = |id: &str| (st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < RECENT));
                let get = |id: &str| st.get(id);
                ui::render(&mut px, &l, &ui::Live { tile: &tile, get: &get, flash: now.1 .1, ctx: &now.1 .3 });
                if let Some(n) = &now.1 .2 {
                    ui::banner(&mut px, n);
                }
                write(&fb, &px, &l);
                crate::ffi::video_place(l.video);
                // Apps wait for this before they rely on what the screen shows.
                let page = now.1 .3.page.map_or("", |p| l.pages[p].as_str()).to_string();
                if drawn.as_ref() != Some(&(gen, page.clone())) {
                    st.set("drawn", &format!("{{\"gen\":{gen},\"page\":{}}}", crate::api::esc(&page)));
                    drawn = Some((gen, page));
                }
                last = Some(now);
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
}

/// Writes everything but the video band, which the camera owns.
fn write(fb: &std::fs::File, px: &[u16], l: &Layout) {
    let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
    let row = ui::W * 2;
    for (y, r) in bytes.chunks(row).enumerate() {
        // Rows that cross the video get the two segments beside it.
        let segs = match l.video {
            Some((vx, vy)) if (vy..vy + layout::VIDEO_H).contains(&y) => vec![(0, vx * 2), ((vx + layout::VIDEO_W) * 2, row)],
            _ => vec![(0, row)],
        };
        for (a, b) in segs.into_iter().filter(|(a, b)| a < b) {
            if let Err(e) = fb.write_all_at(&r[a..b], (y * row + a) as u64) {
                eprintln!("oetd: fb1: {e}");
            }
        }
    }
}
