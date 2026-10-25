// Owns /dev/fb1 below the camera band: draws the tile grid from the tile texts of the other backends.
use super::{publish, IDS};
use crate::{state::State, ui};
use std::{
    fs::OpenOptions,
    os::unix::fs::FileExt,
    sync::{atomic::{AtomicU32, Ordering}, Arc},
    thread,
    time::Duration,
};

pub const ID: &str = "display";
/// Screen tests asked for (tap or `set display test`); the draw loop runs each one.
static ASKED: AtomicU32 = AtomicU32::new(0);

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
        let mut last: Vec<(String, bool)> = vec![];
        let mut done = 0;

        loop {
            if ASKED.load(Ordering::SeqCst) != done {
                done = ASKED.load(Ordering::SeqCst);
                write(&fb, &vec![0xffffu16; ui::W * ui::H]);
                thread::sleep(Duration::from_millis(1500));
                show(&st, done);
                last.clear(); // forces the redraw below
            }
            let now: Vec<(String, bool)> = IDS
                .iter()
                .map(|id| (st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < Duration::from_millis(1500))))
                .collect();
            if now != last {
                let tiles: Vec<ui::Tile> = IDS.iter().zip(&now).map(|(id, (v, recent))| ui::Tile { title: id, value: v, recent: *recent }).collect();
                ui::draw(&mut px, &tiles);
                write(&fb, &px);
                last = now;
            }
            thread::sleep(Duration::from_millis(250));
        }
    });
}

/// Writes everything but the video band, which the camera owns.
fn write(fb: &std::fs::File, px: &[u16]) {
    let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
    // Rows beside the video get two segments; the camera owns the middle.
    let (vx, vw, vh) = (ui::VIDEO.0 * 2, ui::VIDEO.2 * 2, ui::VIDEO.3);
    for (y, row) in bytes.chunks(ui::W * 2).enumerate() {
        let segs: &[(usize, usize)] = if y < vh { &[(0, vx), (vx + vw, ui::W * 2)] } else { &[(0, ui::W * 2)] };
        for &(a, b) in segs {
            if let Err(e) = fb.write_all_at(&row[a..b], (y * ui::W * 2 + a) as u64) {
                eprintln!("oetd: fb1: {e}");
            }
        }
    }
}
