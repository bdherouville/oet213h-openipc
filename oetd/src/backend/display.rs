// Owns /dev/fb1 below the camera band: draws the tile grid from the tile texts of the other backends.
use super::{publish, IDS};
use crate::{state::State, ui};
use std::{
    fs::OpenOptions,
    os::unix::fs::FileExt,
    sync::Arc,
    thread,
    time::Duration,
};

pub const ID: &str = "display";

pub fn spawn(st: &Arc<State>) {
    publish(st, ID, "{\"width\":600,\"height\":1024,\"format\":\"argb1555\"}", "600x1024\nargb1555");
    let Ok(fb) = OpenOptions::new().write(true).open("/dev/fb1") else {
        eprintln!("oetd: cannot open /dev/fb1");
        return;
    };
    let st = st.clone();
    thread::spawn(move || {
        // The video region is never written here (the camera owns it).
        let mut px = vec![0x8000u16; ui::W * ui::H];
        let mut last: Vec<(String, bool)> = vec![];

        loop {
            let now: Vec<(String, bool)> = IDS
                .iter()
                .map(|id| (st.tile(id), st.changed_at(id).is_some_and(|t| t.elapsed() < Duration::from_millis(1500))))
                .collect();
            if now != last {
                let tiles: Vec<ui::Tile> = IDS.iter().zip(&now).map(|(id, (v, recent))| ui::Tile { title: id, value: v, recent: *recent }).collect();
                ui::draw(&mut px, &tiles);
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
                last = now;
            }
            thread::sleep(Duration::from_millis(250));
        }
    });
}
