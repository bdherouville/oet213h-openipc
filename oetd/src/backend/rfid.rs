// Reader MCU framing on /dev/ttyAMA1: `FF cmd len data.. sum`, sum = cmd..last data mod 256.
pub const ID: &str = "rfid";

#[derive(Debug, PartialEq)]
pub struct Frame {
    pub cmd: u8,
    pub data: Vec<u8>,
}

pub fn frame(cmd: u8, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0xFF, cmd, data.len() as u8];
    f.extend_from_slice(data);
    let sum = f[1..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    f.push(sum);
    f
}

/// Takes every complete valid frame off `buf`; resyncs on garbage, keeps an incomplete tail.
pub fn frames(buf: &mut Vec<u8>) -> Vec<Frame> {
    let mut out = vec![];
    let mut i = 0;
    while i + 3 <= buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let n = buf[i + 2] as usize;
        if i + 4 + n > buf.len() {
            break;
        }
        let body = &buf[i + 1..i + 3 + n];
        if body.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == buf[i + 3 + n] {
            out.push(Frame { cmd: buf[i + 1], data: buf[i + 3..i + 3 + n].to_vec() });
            i += 4 + n;
        } else {
            i += 1;
        }
    }
    buf.drain(..i);
    out
}

/// The 4-byte UID of a card-read frame (cmd 0x20).
pub fn uid(f: &Frame) -> Option<[u8; 4]> {
    (f.cmd == 0x20).then(|| f.data.as_slice().try_into().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_frames() {
        // phone frame from rfid.md, then the version reply, split across reads
        let mut b = vec![0xFF, 0x20, 0x04, 0x08, 0xF9, 0x7C, 0x8A, 0x2B, 0xAA, 0xFF, 0xA8, 0x01];
        let v = frames(&mut b);
        assert_eq!(v.len(), 1);
        assert_eq!(uid(&v[0]), Some([0x08, 0xF9, 0x7C, 0x8A]));
        assert_eq!(b, [0xFF, 0xA8, 0x01]);
        b.extend([0x06, 0xAF]);
        let v = frames(&mut b);
        assert_eq!(v, [Frame { cmd: 0xA8, data: vec![6] }]);
        assert!(uid(&v[0]).is_none() && b.is_empty());
    }

    #[test]
    fn bad_sum_is_skipped() {
        let mut b = vec![0xFF, 0x20, 0x04, 1, 2, 3, 4, 0x00];
        b.extend(frame(0x20, &[1, 2, 3, 4]));
        assert_eq!(frames(&mut b).len(), 1);
    }

    #[test]
    fn builder_matches_spec() {
        assert_eq!(frame(0xA8, &[]), [0xFF, 0xA8, 0x00, 0xA8]);
    }
}
