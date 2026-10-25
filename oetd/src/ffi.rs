// The C shim (csrc/, tools/oet-probe/csrc/) exists on the board only; host builds get stubs that fail.
use std::sync::Mutex;

/// MPP is used by one caller at a time: the camera restarts SYS/VB, audio borrows them.
pub static MPP: Mutex<()> = Mutex::new(());

#[cfg(target_arch = "arm")]
mod c {
    use std::ffi::{c_char, CString};

    extern "C" {
        fn oet_video_start() -> i32;
        fn oet_video_stop() -> i32;
        fn oet_video_frames() -> u32;
        fn oet_video_place(x: i32, y: i32, on: i32);
        fn oet_cam_antiflicker(hz: i32) -> i32;
        fn oet_ao_play(pcm: *const i16, samples: u32, volume_db: i32) -> i32;
        fn oet_ai_record(pcm: *mut i16, samples: u32, input_db: u32) -> i32;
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
    /// Moves the camera band to (x, y), or hides it with None.
    pub fn video_place(at: Option<(usize, usize)>) {
        let (x, y) = at.unwrap_or((131, 0));
        unsafe { oet_video_place(x as i32, y as i32, at.is_some() as i32) };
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
    pub fn video_place(_: Option<(usize, usize)>) {}
    pub fn antiflicker(_: u8) -> bool {
        false
    }
    pub fn ao_play(_: &[i16], _: i32) -> bool {
        false
    }
    pub fn ai_record(_: &mut [i16], _: u32) -> bool {
        false
    }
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
