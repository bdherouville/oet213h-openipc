// The C shim (csrc/, tools/oet-probe/csrc/) exists on the board only; host builds get stubs that fail.
use std::sync::Mutex;

extern "C" {
    #[link_name = "kill"]
    fn c_kill(pid: i32, sig: i32) -> i32;
}

/// SIGTERM-style signal to a process (pid > 0) or a process group (pid < 0); 0 is never sent
/// (it would reach oetd's own group).
pub fn kill(pid: i32, sig: i32) {
    if pid != 0 {
        unsafe { c_kill(pid, sig) };
    }
}

/// MPP is used by one caller at a time: the camera restarts SYS/VB, audio borrows them.
pub static MPP: Mutex<()> = Mutex::new(());

#[cfg(target_arch = "arm")]
mod c {
    use std::ffi::{c_char, CString};

    extern "C" {
        fn oet_video_start() -> i32;
        fn oet_video_stop() -> i32;
        fn oet_video_frames() -> u32;
        fn oet_video_grab(out: *mut u16) -> u32;
        fn oet_video_place(x: i32, y: i32, w: i32, h: i32, on: i32, screen: *const u16, r0: i32, r1: i32);
        fn oet_jpeg(buf: *mut u8, cap: u32, quality: u32) -> i32;
        fn oet_cam_antiflicker(hz: i32) -> i32;
        fn oet_ao_play(pcm: *const i16, samples: u32, volume_db: i32) -> i32;
        fn oet_ai_record(pcm: *mut i16, samples: u32, input_db: u32) -> i32;
        fn oet_audio_open(rate: u32, out: i32, inp: i32, volume_db: i32, input_db: u32) -> u32;
        fn oet_audio_send(pcm: *const i16) -> i32;
        fn oet_audio_read(pcm: *mut i16) -> i32;
        fn oet_audio_drain();
        fn oet_audio_close() -> i32;
        fn oet_h264_start(kbps: u32) -> i32;
        fn oet_h264_read(buf: *mut u8, cap: u32) -> i32;
        fn oet_h264_stop();
        fn oet_mem_access(addr: u32, value: *mut u32, write: i32) -> i32;
        fn oet_ipv4(name: *const c_char, out: *mut c_char, len: u32) -> i32;
    }

    pub fn video_start() -> bool {
        unsafe { oet_video_start() == 0 }
    }
    pub fn video_stop() {
        unsafe { oet_video_stop() };
    }
    pub fn video_frames() -> u32 {
        unsafe { oet_video_frames() }
    }
    /// The camera picture of the band without the overlay, halved: (w, h, pixels), None without a picture.
    pub fn video_grab() -> Option<(usize, usize, Vec<u16>)> {
        let mut px = vec![0u16; crate::ui::W / 2 * crate::ui::H / 2];
        let r = unsafe { oet_video_grab(px.as_mut_ptr()) } as usize;
        let (w, h) = (r & 0xffff, r >> 16);
        (r != 0).then(|| (w, h, px[..w * h].to_vec()))
    }
    /// Moves and sizes the camera band, or hides it with None. `screen` is the whole 600x1024 frame
    /// oetd drew: its opaque pixels inside the band are drawn over the video. Only the band rows in `rows` are
    /// taken again, unless the band moved.
    pub fn video_place(at: Option<(usize, usize, usize, usize)>, screen: &[u16], rows: std::ops::Range<usize>) {
        assert!(screen.len() >= crate::ui::W * crate::ui::H);
        let (x, y, w, h) = at.unwrap_or((0, 0, 0, 0));
        unsafe { oet_video_place(x as i32, y as i32, w as i32, h as i32, at.is_some() as i32, screen.as_ptr(), rows.start as i32, rows.end as i32) };
    }
    /// One JPEG of the camera's full frame into buf: Ok(len), Err(true) when the camera is off.
    pub fn jpeg(buf: &mut [u8], quality: u32) -> Result<usize, bool> {
        match unsafe { oet_jpeg(buf.as_mut_ptr(), buf.len() as u32, quality) } {
            n if n > 0 => Ok(n as usize),
            n => Err(n == -2),
        }
    }
    pub fn antiflicker(hz: u8) -> bool {
        unsafe { oet_cam_antiflicker(hz as i32) == 0 }
    }
    pub fn ao_play(pcm: &[i16], volume_db: i32) -> bool {
        unsafe { oet_ao_play(pcm.as_ptr(), pcm.len() as u32, volume_db) == 0 }
    }
    pub fn ai_record(pcm: &mut [i16], input_db: u32) -> bool {
        unsafe { oet_ai_record(pcm.as_mut_ptr(), pcm.len() as u32, input_db) == 0 }
    }
    /// The 20 ms frame size in samples, or None.
    pub fn audio_open(rate: u32, out: bool, inp: bool, volume_db: i32, input_db: u32) -> Option<usize> {
        let n = unsafe { oet_audio_open(rate, out as i32, inp as i32, volume_db, input_db) };
        (n > 0).then_some(n as usize)
    }
    /// One frame of the size audio_open gave.
    pub fn audio_send(pcm: &[i16]) -> bool {
        unsafe { oet_audio_send(pcm.as_ptr()) == 0 }
    }
    pub fn audio_read(pcm: &mut [i16]) -> Option<usize> {
        let n = unsafe { oet_audio_read(pcm.as_mut_ptr()) };
        (n >= 0).then_some(n as usize)
    }
    pub fn audio_drain() {
        unsafe { oet_audio_drain() }
    }
    pub fn audio_close() {
        unsafe { oet_audio_close() };
    }
    /// Ok, or Err(true) when the camera is off or the encoder taken.
    pub fn h264_start(kbps: u32) -> Result<(), bool> {
        match unsafe { oet_h264_start(kbps) } {
            0 => Ok(()),
            rc => Err(rc == 2),
        }
    }
    /// One frame into buf: Some(len), Some(0) when none came in 2 s, None when the encoder is gone.
    pub fn h264_read(buf: &mut [u8]) -> Option<usize> {
        let n = unsafe { oet_h264_read(buf.as_mut_ptr(), buf.len() as u32) };
        (n >= 0).then_some(n as usize)
    }
    pub fn h264_stop() {
        unsafe { oet_h264_stop() }
    }
    pub fn mem_read(addr: u32) -> Option<u32> {
        let mut v = 0;
        (unsafe { oet_mem_access(addr, &mut v, 0) } == 0).then_some(v)
    }
    pub fn mem_write(addr: u32, mut v: u32) -> bool {
        unsafe { oet_mem_access(addr, &mut v, 1) == 0 }
    }
    pub fn ipv4(name: &str) -> Option<String> {
        let (n, mut out) = (CString::new(name).ok()?, [0 as c_char; 32]);
        if unsafe { oet_ipv4(n.as_ptr(), out.as_mut_ptr(), 32) } != 0 {
            return None;
        }
        Some(unsafe { std::ffi::CStr::from_ptr(out.as_ptr()) }.to_string_lossy().into_owned())
    }
}

#[cfg(not(target_arch = "arm"))]
mod c {
    pub fn video_start() -> bool {
        false
    }
    pub fn video_stop() {}
    pub fn video_frames() -> u32 {
        0
    }
    pub fn video_grab() -> Option<(usize, usize, Vec<u16>)> {
        None
    }
    pub fn video_place(_: Option<(usize, usize, usize, usize)>, _: &[u16], _: std::ops::Range<usize>) {}
    pub fn jpeg(_: &mut [u8], _: u32) -> Result<usize, bool> {
        Err(false)
    }
    pub fn antiflicker(_: u8) -> bool {
        false
    }
    pub fn ao_play(_: &[i16], _: i32) -> bool {
        false
    }
    pub fn ai_record(_: &mut [i16], _: u32) -> bool {
        false
    }
    pub fn audio_open(_: u32, _: bool, _: bool, _: i32, _: u32) -> Option<usize> {
        None
    }
    pub fn audio_send(_: &[i16]) -> bool {
        false
    }
    pub fn audio_read(_: &mut [i16]) -> Option<usize> {
        None
    }
    pub fn audio_drain() {}
    pub fn audio_close() {}
    pub fn h264_start(_: u32) -> Result<(), bool> {
        Err(false)
    }
    pub fn h264_read(_: &mut [u8]) -> Option<usize> {
        None
    }
    pub fn h264_stop() {}
    pub fn mem_read(_: u32) -> Option<u32> {
        None
    }
    pub fn mem_write(_: u32, _: u32) -> bool {
        false
    }
    pub fn ipv4(_: &str) -> Option<String> {
        None
    }
}

pub use c::*;
