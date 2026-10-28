// Binary streams on /run/oetd.sock (docs/spec/oetd-services.md §2, §3): after `{"ok":true}` the
// connection carries raw bytes until one side stops. One client per kind at a time.
use crate::{
    backend::{mic, speaker},
    ffi,
    state::State,
};
use std::{
    io::{BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        MutexGuard,
    },
    thread,
};

static H264: AtomicBool = AtomicBool::new(false);
/// Set when oetd stops: a PCM stream lets go of MPP so that the camera can stop VI.
static CLOSE: AtomicBool = AtomicBool::new(false);

pub fn shutdown() {
    CLOSE.store(true, Ordering::SeqCst);
}

pub enum Stream {
    /// S16LE mono at `rate`: `out` = the client's bytes go to the speaker, `inp` = the mic's to the client.
    Pcm { out: bool, inp: bool, frame: usize, _mpp: MutexGuard<'static, ()> },
    H264,
    /// One JPEG of the full camera frame, written then the connection closes.
    Jpeg(Vec<u8>),
}

pub fn usage() -> String {
    "usage: stream pcm play|record|duplex 8000|16000|48000 | stream h264 [256..8192 kbps] | stream jpeg [1..99 quality]".into()
}

/// Parses `stream …` and takes the hardware, so that a refusal comes back as a JSON error.
pub fn open(arg: &str, st: &State) -> Result<Stream, String> {
    let w: Vec<&str> = arg.split_whitespace().collect();
    match w[..] {
        ["pcm", mode, rate] => {
            let (out, inp) = match mode {
                "play" => (true, false),
                "record" => (false, true),
                "duplex" => (true, true),
                _ => return Err(usage()),
            };
            let rate: u32 = rate.parse().ok().filter(|r| [8000, 16000, 48000].contains(r)).ok_or_else(usage)?;
            let mpp = ffi::MPP.lock().unwrap(); // the mic meter and tones wait while a stream runs
            let frame = ffi::audio_open(rate, out, inp, speaker::volume_db(), mic::gain_db()).ok_or("audio open failed")?;
            if out {
                if let Err(e) = speaker::amp(true, st, 0) {
                    ffi::audio_close();
                    return Err(e);
                }
            }
            Ok(Stream::Pcm { out, inp, frame, _mpp: mpp })
        }
        ["h264"] | ["h264", _] => {
            let kbps: u32 = w.get(1).map_or(Some(2048), |k| k.parse().ok().filter(|k| (256..=8192).contains(k))).ok_or_else(usage)?;
            if H264.swap(true, Ordering::SeqCst) {
                return Err("h264: another client has the stream".into());
            }
            ffi::h264_start(kbps).map(|_| Stream::H264).map_err(|off| {
                H264.store(false, Ordering::SeqCst);
                if off { "h264: the camera is off".into() } else { "h264: encoder start failed".into() }
            })
        }
        ["jpeg"] | ["jpeg", _] => {
            let q: u32 = w.get(1).map_or(Some(90), |q| q.parse().ok().filter(|q| (1..=99).contains(q))).ok_or_else(usage)?;
            let mut buf = vec![0u8; 4 << 20];
            let n = ffi::jpeg(&mut buf, q).map_err(|off| if off { "jpeg: the camera is off" } else { "jpeg: encode failed" })?;
            buf.truncate(n);
            Ok(Stream::Jpeg(buf))
        }
        _ => Err(usage()),
    }
}

/// Reads up to `b.len()` bytes; fewer only at the end of the input, or when oetd stops.
fn fill(r: &mut impl Read, b: &mut [u8]) -> usize {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    let mut n = 0;
    while n < b.len() && !CLOSE.load(Ordering::SeqCst) {
        match r.read(&mut b[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if matches!(e.kind(), WouldBlock | TimedOut | Interrupted) => {} // the read timeout: look at CLOSE
            Err(_) => break,
        }
    }
    n
}

/// Runs the stream until the client goes away (or, for play, until its input ends).
pub fn run(s: Stream, mut r: BufReader<UnixStream>, mut w: UnixStream, st: &State) {
    match s {
        Stream::Jpeg(b) => {
            let _ = w.write_all(&b);
        }
        Stream::H264 => {
            let mut buf = vec![0u8; 1 << 20];
            while let Some(n) = ffi::h264_read(&mut buf) {
                if w.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            ffi::h264_stop();
            H264.store(false, Ordering::SeqCst);
        }
        Stream::Pcm { out, inp, frame, _mpp } => {
            let stop = AtomicBool::new(false);
            let _ = r.get_ref().set_read_timeout(Some(std::time::Duration::from_millis(500)));
            let _ = w.set_write_timeout(Some(std::time::Duration::from_secs(2))); // a client that stopped reading ends it
            thread::scope(|sc| {
                if inp {
                    let Ok(mut w) = w.try_clone() else { return };
                    let stop = &stop;
                    sc.spawn(move || {
                        let mut pcm = vec![0i16; frame];
                        while !stop.load(Ordering::SeqCst) && !CLOSE.load(Ordering::SeqCst) {
                            let Some(n) = ffi::audio_read(&mut pcm) else { break };
                            let b: Vec<u8> = pcm[..n].iter().flat_map(|s| s.to_le_bytes()).collect();
                            if w.write_all(&b).is_err() {
                                break;
                            }
                        }
                        stop.store(true, Ordering::SeqCst);
                        let _ = w.shutdown(Shutdown::Read); // wakes the reader below; the client sees EOF only once the amp is off
                    });
                }
                if out {
                    let (mut b, mut pcm) = (vec![0u8; frame * 2], vec![0i16; frame]);
                    while !stop.load(Ordering::SeqCst) {
                        let n = fill(&mut r, &mut b);
                        if n == 0 {
                            break;
                        }
                        b[n..].fill(0);
                        pcm.iter_mut().zip(b.chunks(2)).for_each(|(s, c)| *s = i16::from_le_bytes([c[0], c[1]]));
                        if !ffi::audio_send(&pcm) || n < b.len() {
                            break;
                        }
                    }
                    if !stop.swap(true, Ordering::SeqCst) && !CLOSE.load(Ordering::SeqCst) {
                        ffi::audio_drain();
                    }
                }
            });
            ffi::audio_close();
            if out {
                let _ = speaker::amp(false, st, 0);
            }
            let _ = w.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals() {
        let st = State::default();
        for a in ["", "pcm", "pcm play", "pcm play 44100", "pcm sing 8000", "h264 100", "h264 2048 x", "mjpeg", "jpeg 0", "jpeg 100", "jpeg x"] {
            assert!(open(a, &st).err().is_some_and(|e| e.starts_with("usage: stream")), "{a}");
        }
        // The host has no MPP: valid requests fail at the hardware, and the h264 slot is given back.
        assert_eq!(open("pcm duplex 16000", &st).err().as_deref(), Some("audio open failed"));
        assert_eq!(open("h264", &st).err().as_deref(), Some("h264: encoder start failed"));
        assert!(!H264.load(Ordering::SeqCst));
        assert_eq!(open("jpeg 80", &st).err().as_deref(), Some("jpeg: encode failed"));
    }

    #[test]
    fn fill_stops_short_only_at_the_end() {
        let mut r: &[u8] = &[1, 2, 3, 4, 5];
        let mut b = [9u8; 4];
        assert_eq!(fill(&mut r, &mut b), 4);
        assert_eq!(fill(&mut r, &mut b), 1);
        assert_eq!(fill(&mut r, &mut b), 0);
    }
}
