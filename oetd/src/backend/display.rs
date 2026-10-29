// Owns /dev/fb1 outside the camera band: draws the current layout from the state of the other backends.
// Inside the band, what the widgets draw goes to video.c as the overlay of each frame.
use super::publish;
use crate::{
    layout::{self, Kind, Layout},
    state::State,
    ui,
};
use std::{
    fs::OpenOptions,
    os::unix::fs::FileExt,
    sync::{atomic::{AtomicU32, Ordering}, Arc, Condvar, Mutex},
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
    wake();
}

/// Set by anything that changes what the screen shows; the draw loop waits on it instead of polling.
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// Fallback for what changes with time alone: the tap flash, the "recent" highlight, the notice.
const POLL: Duration = Duration::from_millis(50);
/// After a wake, draw once the changes have stopped for SETTLE (an app sets dozens of variables and a page
/// per tap), but no later than SETTLE_MAX after the first one.
const SETTLE: Duration = Duration::from_millis(2);
const SETTLE_MAX: Duration = Duration::from_millis(30);

pub fn wake() {
    *WAKE.0.lock().unwrap() = true;
    WAKE.1.notify_one();
}

fn wait() {
    let g = WAKE.0.lock().unwrap();
    let mut g = WAKE.1.wait_timeout_while(g, POLL, |w| !*w).unwrap().0;
    let woke = std::mem::take(&mut *g);
    drop(g);
    let first = Instant::now();
    if woke {
        loop {
            thread::sleep(SETTLE);
            if !std::mem::take(&mut *WAKE.0.lock().unwrap()) || first.elapsed() >= SETTLE_MAX {
                break;
            }
        }
    }
}

/// Everything a redraw depends on, so the loop redraws only on change.
type Inputs = (Vec<(String, bool)>, Option<usize>, Option<String>, ui::View, (u64, u64));
fn inputs(st: &State, l: &Layout, c: &layout::Ctx) -> Inputs {
    let vals = l.widgets.iter().filter_map(|w| match &w.kind {
        Kind::Tile { id, .. } => Some((st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < RECENT))),
        Kind::Value { id, .. } => Some((st.get(id).unwrap_or_default(), false)),
        _ => None,
    });
    let flash = TAPPED.lock().unwrap().filter(|t| t.1.elapsed() < FLASH).map(|t| t.0);
    (vals.collect(), flash, layout::notice(), ui::view(l, c), (layout::ram_images_gen(), layout::ink_gen()))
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
        let mut last: Option<(u64, Inputs)> = None;
        let mut done = 0;
        let mut drawn = None; // (layout gen, page) last announced
        let mut shown: Option<(Vec<u16>, Option<layout::Rect>)> = None; // what fb1 holds outside the band
        let mut seen = ui::InkSeen::new(); // the ink points `shown` has
        let mut scratch = vec![0u16; ui::W * ui::H]; // a partial repaint draws here, then its rows go to px

        loop {
            let (gen, l) = layout::current();
            if ASKED.load(Ordering::SeqCst) != done {
                done = ASKED.load(Ordering::SeqCst);
                write(&fb, &vec![0xffffu16; ui::W * ui::H], l.video_at(&layout::ctx(&l)), None, 0..ui::H);
                shown = None;
                thread::sleep(Duration::from_millis(1500));
                show(&st, done);
                last = None; // forces the redraw below
            }
            let c = layout::ctx(&l);
            let now = (gen, inputs(&st, &l, &c));
            // Only an ink grew: draw its new segments onto what is shown, not the whole screen.
            let only_ink = last.as_ref().is_some_and(|(g, i)| {
                *g == now.0 && i.4 .1 != now.1 .4 .1 && (&i.0, i.1, &i.2, &i.3, i.4 .0) == (&now.1 .0, now.1 .1, &now.1 .2, &now.1 .3, now.1 .4 .0)
            });
            if let (true, Some((prev, band))) = (only_ink, &shown) {
                let band = *band;
                if let Some(s) = ui::ink_delta(&mut px, &l, &c, &seen) {
                    write(&fb, &px, band, Some(prev), 0..ui::H);
                    (shown, seen, last) = (Some((px.clone(), band)), s, Some(now));
                    wait();
                    continue;
                }
            }
            if last.as_ref() != Some(&now) {
                seen = ui::ink_seen(&l, &c);
                let tile = |id: &str| (st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < RECENT));
                let get = |id: &str| st.get(id);
                let live = ui::Live { tile: &tile, get: &get, flash: now.1 .1, ctx: &c };
                // Only the view or a tap flash changed: repaint the rows of the widgets concerned (#12).
                let part = last.as_ref().filter(|(g, i)| {
                    shown.is_some() && *g == now.0 && now.1 .2.is_none() && (&i.0, &i.2, i.3 .0, i.4) == (&now.1 .0, &now.1 .2, now.1 .3 .0, now.1 .4)
                });
                // The rows of px that may now differ from what is shown.
                let span = match part.map(|(_, i)| ui::dirty(&l, &i.3, &now.1 .3, [i.1, now.1 .1])) {
                    Some(None) => 0..0,
                    Some(Some(r)) => {
                        ui::render_rows(&mut scratch, &l, &live, r.clone());
                        px[r.start * ui::W..r.end * ui::W].copy_from_slice(&scratch[r.start * ui::W..r.end * ui::W]);
                        r
                    }
                    None => {
                        ui::render(&mut px, &l, &live);
                        0..ui::H
                    }
                };
                if let Some(n) = &now.1 .2 {
                    ui::banner(&mut px, n);
                }
                // The band moves first: once video_place returns, no frame lands where the screen goes.
                // Only the rows that changed, unless the band moved (its old place must be repainted).
                let band = l.video_at(&c);
                let prev = shown.as_ref().filter(|s| s.1 == band).map(|s| s.0.as_slice());
                let differs = |y: &usize| prev.is_none_or(|p| p[y * ui::W..(y + 1) * ui::W] != px[y * ui::W..(y + 1) * ui::W]);
                let rows = match band {
                    Some((_, vy, _, vh)) => {
                        let ys = span.start.max(vy)..span.end.min(vy + vh);
                        match (ys.clone().find(differs), ys.rev().find(differs)) {
                            (Some(a), Some(b)) => a - vy..b + 1 - vy,
                            _ => 0..0,
                        }
                    }
                    None => 0..0,
                };
                if prev.is_none() || !rows.is_empty() {
                    crate::ffi::video_place(band, &px, rows);
                }
                write(&fb, &px, band, prev, span.clone());
                match &mut shown {
                    Some((s, b)) if *b == band => s[span.start * ui::W..span.end * ui::W].copy_from_slice(&px[span.start * ui::W..span.end * ui::W]),
                    _ => shown = Some((px.clone(), band)),
                }
                // Apps wait for this before they rely on what the screen shows.
                let page = c.page.map_or("", |p| l.pages[p].as_str()).to_string();
                if drawn.as_ref() != Some(&(gen, page.clone())) {
                    st.set("drawn", &format!("{{\"gen\":{gen},\"page\":{}}}", crate::api::esc(&page)));
                    drawn = Some((gen, page));
                }
                last = Some(now);
            }
            wait();
        }
    });
}

/// Writes everything but the video band, which the camera owns; with `prev`, only the rows that differ.
/// Rows outside `span` are known to be unchanged.
fn write(fb: &std::fs::File, px: &[u16], band: Option<layout::Rect>, prev: Option<&[u16]>, span: std::ops::Range<usize>) {
    let row = ui::W * 2;
    for (y, p) in px.chunks(ui::W).enumerate().take(span.end).skip(span.start) {
        if prev.is_some_and(|q| q[y * ui::W..(y + 1) * ui::W] == *p) {
            continue;
        }
        let r: Vec<u8> = p.iter().flat_map(|p| p.to_le_bytes()).collect();
        // Rows that cross the video get the two segments beside it.
        let segs = match band {
            Some((vx, vy, vw, vh)) if (vy..vy + vh).contains(&y) => vec![(0, vx * 2), ((vx + vw) * 2, row)],
            _ => vec![(0, row)],
        };
        for (a, b) in segs.into_iter().filter(|(a, b)| a < b) {
            if let Err(e) = fb.write_all_at(&r[a..b], (y * row + a) as u64) {
                eprintln!("oetd: fb1: {e}");
            }
        }
    }
}
