// evdev input_event, 32-bit ARM layout: tv_sec u32, tv_usec u32, type u16, code u16, value i32.
use super::{ink_begin, ink_end, ink_move, on_press, on_release, publish};
use crate::state::State;
use std::{fs::File, io::Read, sync::Arc, thread};

pub const ID: &str = "touch";
const DEV: &str = "/dev/input/event0";

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;
pub const BTN_TOUCH: u16 = 0x14a;
pub const ABS_MT_X: u16 = 0x35;
pub const ABS_MT_Y: u16 = 0x36;

#[derive(Debug, PartialEq)]
pub struct Event {
    pub ty: u16,
    pub code: u16,
    pub value: i32,
}

pub fn parse(b: &[u8; 16]) -> Event {
    Event {
        ty: u16::from_le_bytes([b[8], b[9]]),
        code: u16::from_le_bytes([b[10], b[11]]),
        value: i32::from_le_bytes([b[12], b[13], b[14], b[15]]),
    }
}

/// Folds events into one (x, y, down) per SYN_REPORT.
#[derive(Default)]
pub struct Touch {
    x: i32,
    y: i32,
    down: bool,
}

impl Touch {
    pub fn feed(&mut self, e: &Event) -> Option<(i32, i32, bool)> {
        match (e.ty, e.code) {
            (EV_ABS, ABS_MT_X) => self.x = e.value,
            (EV_ABS, ABS_MT_Y) => self.y = e.value,
            (EV_KEY, BTN_TOUCH) => self.down = e.value != 0,
            (EV_SYN, 0) => return Some((self.x, self.y, self.down)),
            _ => {}
        }
        None
    }
}


pub fn spawn(st: &Arc<State>) {
    publish(st, ID, "{\"down\":false,\"x\":0,\"y\":0}", "up");
    let Ok(mut dev) = File::open(DEV) else {
        eprintln!("oetd: cannot open {DEV}");
        return;
    };
    let st = st.clone();
    thread::spawn(move || {
        let (mut t, mut was_down, mut b) = (Touch::default(), false, [0u8; 16]);
        let (mut pressed, mut inking) = (None, None);
        while dev.read_exact(&mut b).is_ok() {
            let Some((x, y, down)) = t.feed(&parse(&b)) else { continue };
            publish(&st, ID, &format!("{{\"down\":{down},\"x\":{x},\"y\":{y}}}"), &format!("{}\nx={x}\ny={y}", if down { "down" } else { "up" }));
            match (down, was_down, &inking) {
                // A finger on an `ink` draws; anywhere else it is a press and a release.
                (true, false, _) => {
                    inking = ink_begin(x, y, &st);
                    if inking.is_none() {
                        pressed = on_press(x, y, &st);
                    }
                }
                (true, true, Some(ink)) => ink_move(ink, x, y),
                (false, true, Some(_)) => ink_end(inking.take().unwrap(), &st),
                (false, true, None) => on_release(x, y, pressed.take(), &st),
                _ => {}
            }
            was_down = down;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(ty: u16, code: u16, value: i32) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[..4].copy_from_slice(&0x9226u32.to_le_bytes());
        b[8..10].copy_from_slice(&ty.to_le_bytes());
        b[10..12].copy_from_slice(&code.to_le_bytes());
        b[12..].copy_from_slice(&value.to_le_bytes());
        b
    }

    #[test]
    fn touch_sample_from_spec() {
        // x=155 (0x9b) y=925 (0x39d) BTN_TOUCH down, then SYN_REPORT
        let mut t = Touch::default();
        let ev = [raw(3, 0x35, 155), raw(3, 0x36, 925), raw(1, 0x14a, 1), raw(0, 0, 0)];
        assert_eq!(parse(&ev[0]), Event { ty: 3, code: 0x35, value: 155 });
        let out: Vec<_> = ev.iter().filter_map(|b| t.feed(&parse(b))).collect();
        assert_eq!(out, [(155, 925, true)]);
        assert_eq!(t.feed(&parse(&raw(1, 0x14a, 0))), None);
        assert_eq!(t.feed(&parse(&raw(0, 0, 0))), Some((155, 925, false)));
    }
}
