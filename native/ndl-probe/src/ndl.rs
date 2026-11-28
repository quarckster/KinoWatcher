// FFI for LG's NDL DirectMedia, API v1 (webOS 4, pre-webOS 5): libNDL_directmedia.so.1.
// From the webOS SDK headers (usr/include/libndl-media/NDL_directmedia_v1.h,
// _types.h), reverse-engineered by the webOS homebrew community.
#![allow(dead_code)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ulonglong, c_void};

// NDL_DIRECTVIDEO_SRC_TYPE: only H264 is known for API v1.
pub const VIDEO_SRC_H264: c_int = 1;

// NDL_DIRECTAUDIO_SRC_TYPE
pub const AUDIO_SRC_PCM: c_int = 1;
pub const AUDIO_SRC_AC3: c_int = 2;
/// audio/mpeg, mpegversion=4, stream-format=adts
pub const AUDIO_SRC_AAC: c_int = 3;

// NDL_DIRECTAUDIO_SAMPLING_FREQ
pub const FREQ_44_1KHZ: c_int = 9;
pub const FREQ_48KHZ: c_int = 10;

pub const AUDIO_CH_MAIN: c_int = 0;
pub const NODELAY_DISABLED: c_int = -1;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VideoInfo {
    pub width: c_int,
    pub height: c_int,
    pub source: c_int,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AudioInfo {
    pub number_of_channel: c_uint,
    pub bit_per_sample: c_uint,
    pub no_delay_mode: c_int,
    pub no_delay_upper_time: c_int,
    pub no_delay_lower_time: c_int,
    pub channel: c_int,
    pub source: c_int,
    pub frequency: c_int,
}

pub type ResourceReleased = extern "C" fn(*const c_char);
pub type VideoPlayCallback = extern "C" fn(c_ulonglong);

#[link(name = "NDL_directmedia")]
extern "C" {
    fn NDL_DirectMediaGetError() -> *const c_char;
    fn NDL_DirectMediaInit(app_id: *const c_char, cb: Option<ResourceReleased>) -> c_int;
    fn NDL_DirectMediaQuit() -> c_int;
    fn NDL_DirectMediaSetAppState(state: c_int) -> c_int;
    fn NDL_DirectVideoSetArea(left: c_int, top: c_int, width: c_int, height: c_int) -> c_int;

    fn NDL_DirectAudioOpen(info: *mut AudioInfo) -> c_int;
    fn NDL_DirectAudioClose() -> c_int;
    fn NDL_DirectAudioPlay(buf: *mut c_void, size: c_uint) -> c_int;
    fn NDL_DirectAudioCheckBufferSize(remain: *mut c_uint) -> c_int;

    fn NDL_DirectVideoOpen(info: *mut VideoInfo) -> c_int;
    fn NDL_DirectVideoClose() -> c_int;
    fn NDL_DirectVideoPlay(buf: *mut c_void, size: c_uint) -> c_int;
    fn NDL_DirectVideoStop() -> c_int;
    fn NDL_DirectVideoSetCallback(cb: Option<VideoPlayCallback>) -> c_int;
    fn NDL_DirectVideoPlayWithCallback(buf: *const c_void, size: c_uint, userdata: c_ulonglong) -> c_int;
}

/// NDL result: Ok, or the library's last error message.
pub type Result = std::result::Result<(), String>;

fn check(rc: c_int) -> Result {
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("rc={} ({})", rc, last_error()))
    }
}

pub fn last_error() -> String {
    unsafe {
        let p = NDL_DirectMediaGetError();
        if p.is_null() {
            String::from("-")
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

extern "C" fn on_released(kind: *const c_char) {
    let s = if kind.is_null() { "?".into() } else { unsafe { CStr::from_ptr(kind).to_string_lossy() } };
    eprintln!("NDL: resource released: {}", s);
}

pub fn init(app_id: &str) -> Result {
    let id = CString::new(app_id).unwrap();
    check(unsafe { NDL_DirectMediaInit(id.as_ptr(), Some(on_released)) })
}

/// 0 = foreground, 1 = background.
pub fn set_app_state(state: i32) -> Result {
    check(unsafe { NDL_DirectMediaSetAppState(state) })
}

pub fn quit() -> Result {
    check(unsafe { NDL_DirectMediaQuit() })
}

pub fn video_open(mut info: VideoInfo) -> Result {
    check(unsafe { NDL_DirectVideoOpen(&mut info) })
}

pub fn video_close() -> Result {
    check(unsafe { NDL_DirectVideoClose() })
}

pub fn video_set_area(x: i32, y: i32, w: i32, h: i32) -> Result {
    check(unsafe { NDL_DirectVideoSetArea(x, y, w, h) })
}

/// Feed one access unit (Annex B for H.264).
pub fn video_play(data: &[u8]) -> Result {
    check(unsafe { NDL_DirectVideoPlay(data.as_ptr() as *mut c_void, data.len() as c_uint) })
}

/// Called by NDL per frame fed with `video_play_with_callback` (with its userdata).
pub fn video_set_callback(cb: VideoPlayCallback) -> Result {
    check(unsafe { NDL_DirectVideoSetCallback(Some(cb)) })
}

pub fn video_play_with_callback(data: &[u8], userdata: u64) -> Result {
    check(unsafe { NDL_DirectVideoPlayWithCallback(data.as_ptr() as *const c_void, data.len() as c_uint, userdata) })
}

pub fn audio_open(mut info: AudioInfo) -> Result {
    check(unsafe { NDL_DirectAudioOpen(&mut info) })
}

pub fn audio_close() -> Result {
    check(unsafe { NDL_DirectAudioClose() })
}

/// Feed one audio frame (ADTS for AAC).
pub fn audio_play(data: &[u8]) -> Result {
    check(unsafe { NDL_DirectAudioPlay(data.as_ptr() as *mut c_void, data.len() as c_uint) })
}

pub fn audio_buffer_remaining() -> std::result::Result<u32, String> {
    let mut n: c_uint = 0;
    check(unsafe { NDL_DirectAudioCheckBufferSize(&mut n) }).map(|_| n)
}
