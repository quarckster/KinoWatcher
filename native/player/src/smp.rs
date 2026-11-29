//! LG's Starfish media pipeline (webOS 4) as a [`Sink`]: the hardware
//! decoders behind the browser's MSE, fed through `libplayerAPIs` in
//! BUFFERSTREAM mode, with the app switching control block (`libAcbAPI`)
//! granting the decoder and the screen.
//!
//! `libplayerAPIs` is C++ only; it is called here through its exported
//! symbols (Itanium ABI, C++11 strings), so the build needs no C++.
//! Modelled on ss4s's smp-webos4 module (mariotaku/ss4s, MIT).
//!
//! The pipeline runs in this process but plays for `app_id`, which must be
//! the app in the foreground (ACB drops pipelines of background apps), and
//! the process needs a Luna identity: run an installed binary as root with
//! APPID set (see native/README.md).

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int, c_long};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::media::{Codec, Ns, Unit, SECOND};
use crate::sink::{Feed, Sink, StreamInfo};

// ------------------------------------------------------- libplayerAPIs (C++)

type EventFn = extern "C" fn(c_int, i64, *const c_char, *mut c_void);

/// libstdc++'s std::string (C++11 ABI) on 32-bit ARM.
#[repr(C)]
struct CxxString {
    ptr: *mut u8,
    len: usize,
    buf: [u8; 16],
}

#[link(name = "playerAPIs")]
extern "C" {
    #[link_name = "_ZN17StarfishMediaAPIsC1EPKc"]
    fn sf_new(this: *mut c_void, uid: *const c_char) -> *mut c_void;
    #[link_name = "_ZN17StarfishMediaAPIsD1Ev"]
    fn sf_drop(this: *mut c_void) -> *mut c_void;
    #[link_name = "_ZN17StarfishMediaAPIs10getMediaIDEv"]
    fn sf_media_id(this: *mut c_void) -> *const c_char;
    #[link_name = "_ZN17StarfishMediaAPIs4LoadEPKcPFvixS1_PvES2_"]
    fn sf_load(this: *mut c_void, payload: *const c_char, cb: EventFn, data: *mut c_void) -> bool;
    /// Returns std::string through a hidden pointer (r0), `this` in r1.
    #[link_name = "_ZN17StarfishMediaAPIs4FeedB5cxx11EPKc"]
    fn sf_feed(ret: *mut CxxString, this: *mut c_void, payload: *const c_char);
    #[link_name = "_ZN17StarfishMediaAPIs4PlayEv"]
    fn sf_play(this: *mut c_void) -> bool;
    #[link_name = "_ZN17StarfishMediaAPIs5PauseEv"]
    fn sf_pause(this: *mut c_void) -> bool;
    #[link_name = "_ZN17StarfishMediaAPIs4SeekEPKc"]
    fn sf_seek(this: *mut c_void, millis: *const c_char) -> bool;
    #[link_name = "_ZN17StarfishMediaAPIs7pushEOSEv"]
    fn sf_push_eos(this: *mut c_void) -> bool;
    #[link_name = "_ZN17StarfishMediaAPIs6UnloadEv"]
    fn sf_unload(this: *mut c_void) -> bool;
    #[link_name = "_ZN17StarfishMediaAPIs16notifyForegroundEv"]
    fn sf_notify_foreground(this: *mut c_void) -> bool;
    #[link_name = "_ZN17StarfishMediaAPIs18getCurrentPlaytimeEv"]
    fn sf_current_playtime(this: *mut c_void) -> i64;
}

#[link(name = "stdc++")]
extern "C" {
    #[link_name = "_ZdlPv"]
    fn cxx_delete(p: *mut c_void);
}

/// Most video bytes queued in the pipeline ahead of the position.
const VIDEO_QUEUE_MAX: usize = 6 << 20;

/// LG's header declares the class as 76 + 8 + 4096 bytes of padding.
const SF_SIZE: usize = 8192;

// ----------------------------------------------------------------- libAcbAPI

type AcbFn = extern "C" fn(c_long, c_long, c_long, c_long, c_long, *const c_char);

const PLAYER_TYPE_MSE: c_int = 10;
const SINK_TYPE_MAIN: c_int = 0;
const APPSTATE_FOREGROUND: c_int = 1;
const PLAYSTATE_UNLOADED: c_int = 0;
const PLAYSTATE_LOADED: c_int = 1;
const PLAYSTATE_PLAYING: c_int = 2;
const PLAYSTATE_PAUSED: c_int = 3;

#[link(name = "AcbAPI")]
extern "C" {
    fn AcbAPI_create() -> c_long;
    fn AcbAPI_initialize(acb: c_long, player_type: c_int, app_id: *const c_char, cb: AcbFn) -> bool;
    fn AcbAPI_setMediaId(acb: c_long, id: *const c_char) -> bool;
    fn AcbAPI_setSinkType(acb: c_long, sink: c_int) -> bool;
    fn AcbAPI_setState(acb: c_long, app: c_int, play: c_int, task: *mut c_long) -> c_int;
    fn AcbAPI_setDisplayWindow(acb: c_long, x: c_long, y: c_long, w: c_long, h: c_long, full: bool, task: *mut c_long) -> c_int;
    fn AcbAPI_setMediaVideoData(acb: c_long, payload: *const c_char, task: *mut c_long) -> c_int;
    fn AcbAPI_finalize(acb: c_long) -> c_int;
    fn AcbAPI_destroy(acb: c_long);
}

extern "C" fn on_acb(_acb: c_long, _task: c_long, event: c_long, _app: c_long, _play: c_long, reply: *const c_char) {
    if event < 0 && !reply.is_null() {
        eprintln!("smp: acb: {}", unsafe { CStr::from_ptr(reply).to_string_lossy() });
    }
}

// ---------------------------------------------------------------- events

/// Counters for diagnostics (shared with whoever holds `SmpSink::stats`).
#[derive(Default)]
pub struct SmpStats {
    pub video: AtomicU64,
    pub audio: AtomicU64,
    pub full: AtomicU64,
    pub dropped_audio: AtomicU64,
    pub frames: AtomicU64,
    /// Latest FRAMEREADY pts as fed (before adding the base), -1 if none.
    pub frame_pts: AtomicI64,
    pub last_reply: Mutex<String>,
    pub flow: AtomicU64,
    /// getCurrentPlaytime's raw value, last read.
    pub playtime: AtomicI64,
}

/// State the pipeline's callback thread shares with the sink.
struct Events {
    api: *mut c_void,
    acb: c_long,
    hdr: bool,
    loaded: AtomicBool,
    eos: AtomicBool,
    frames: AtomicU64,
    /// pts of the latest FRAMEREADY (ns), -1 before the first one.
    frame_pts: AtomicI64,
    frame_at: Mutex<Instant>,
    errors: Mutex<Vec<String>>,
    verbose: bool,
    stats: std::sync::Arc<SmpStats>,
    /// Stay paused once loaded.
    paused: AtomicBool,
}

unsafe impl Send for Events {}
unsafe impl Sync for Events {}

fn event_name(t: c_int) -> &'static str {
    match t {
        0x0 => "FRAMEREADY",
        0x4 => "VIDEO_INFO",
        0x7 => "AUDIO_INFO",
        0x11 => "RESOURCE_INFO",
        0x12 => "INT_ERROR",
        0x13 => "STR_ERROR",
        0x16 => "LOADCOMPLETED",
        0x17 => "UNLOADCOMPLETED",
        0x19 => "SEEKDONE",
        0x1a => "PLAYING",
        0x1b => "PAUSED",
        0x1c => "ENDOFSTREAM",
        0x30 => "DROPPED_FRAME",
        _ => "?",
    }
}

extern "C" fn on_event(t: c_int, num: i64, s: *const c_char, data: *mut c_void) {
    let ev = unsafe { &*(data as *const Events) };
    let text = if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s).to_string_lossy().into_owned() } };
    match t {
        // FRAMEREADY carries the pts (ns) of the frame on screen, a few
        // times a second: the playback clock.
        0x0 => {
            ev.frames.fetch_add(1, Ordering::Relaxed);
            ev.frame_pts.store(num, Ordering::SeqCst);
            ev.stats.frames.fetch_add(1, Ordering::Relaxed);
            ev.stats.frame_pts.store(num, Ordering::Relaxed);
            *ev.frame_at.lock().unwrap() = Instant::now();
            return;
        }
        0x26 | 0x27 | 0x2c | 0x2d | 0x2e | 0x2f => {
            // Flow control and frame counts: log the first few of each.
            if ev.verbose {
                let n = ev.stats.flow.fetch_add(1, Ordering::Relaxed);
                if n < 12 {
                    eprintln!("smp: flow event {:#x} {} {}", t, num, text);
                }
            }
            return;
        }
        _ => {}
    }
    if ev.verbose {
        eprintln!("smp: event {:#x} {} {} {}", t, event_name(t), num, text.chars().take(200).collect::<String>());
    }
    match t {
        0x16 => unsafe {
            // Loaded: we're the main, foreground player; start playing.
            let mut task: c_long = 0;
            AcbAPI_setSinkType(ev.acb, SINK_TYPE_MAIN);
            AcbAPI_setState(ev.acb, APPSTATE_FOREGROUND, PLAYSTATE_LOADED, &mut task);
            // Start at the target (Seek is refused before the load completes).
            ev.loaded.store(true, Ordering::SeqCst);
            if ev.paused.load(Ordering::SeqCst) {
                sf_pause(ev.api);
                AcbAPI_setState(ev.acb, APPSTATE_FOREGROUND, PLAYSTATE_PAUSED, &mut task);
            } else {
                sf_play(ev.api);
                // Without "playing" ACB doesn't grant the video path: no frames.
                AcbAPI_setState(ev.acb, APPSTATE_FOREGROUND, PLAYSTATE_PLAYING, &mut task);
            }
        },
        0x4 => {
            // Video info goes to ACB (it sets up the display path, HDR).
            let mut info = text;
            if ev.hdr && !info.contains("hdrType") {
                info = info.replacen("\"video\":{", "\"video\":{\"hdrType\":\"HDR10\",", 1);
            }
            if let Ok(c) = CString::new(info) {
                let mut task: c_long = 0;
                unsafe { AcbAPI_setMediaVideoData(ev.acb, c.as_ptr(), &mut task) };
            }
        }
        0x1c => ev.eos.store(true, Ordering::SeqCst),
        0x12 | 0x13 => ev.errors.lock().unwrap().push(format!("{} {}", num, text)),
        _ => {}
    }
}

// ------------------------------------------------------------------ sink

pub struct SmpSink {
    app_id: String,
    obj: Box<[u64]>,
    created: bool,
    acb: c_long,
    events: Option<Box<Events>>,
    paused: bool,
    verbose: bool,
    stats: std::sync::Arc<SmpStats>,
    /// Timestamps ($SMP_START_MODE): "rebase" (the default) feeds them
    /// relative to the first video unit after loading, because the
    /// pipeline's clock starts at 0 and would wait until a frame stamped
    /// 594 s is due; "abs" feeds media time (only works from 0:00); "seek"
    /// seeks right after loading (slow; with AC3 it never starts).
    mode: String,
    /// What the pipeline was opened with (to reload it).
    info: Option<StreamInfo>,
    start: Ns,
    base: Option<Ns>,
    /// $SMP_PTS=dts: feed video decode times (as the probe did).
    dts_mode: bool,
    /// Fed data, kept alive until played: the pipeline reads it after Feed
    /// returns. (pts, bytes)
    held: std::collections::VecDeque<(Ns, Vec<u8>, bool)>,
    held_bytes: usize,
    error_since: Option<Instant>,
    /// When the last seek (or load, which may seek) was issued.
    seek_at: Instant,
    /// pts of the first video unit since open (audio before it is dropped).
    first_video: Option<Ns>,
    /// A seek waiting for the first video unit (the new timeline origin).
    pending_seek: Option<Ns>,
    /// Audio of another codec than loaded was fed (see `seek`).
    codec_changed: bool,
    cur_audio: Option<crate::sink::AudioInfo>,
    /// A seek (ms on the pipeline's timeline) waiting for the load.
    deferred_seek: Option<i64>,
}

unsafe impl Send for SmpSink {}

impl SmpSink {
    /// A pipeline playing for `app_id` (the foreground app).
    pub fn new(app_id: &str, verbose: bool) -> SmpSink {
        SmpSink {
            app_id: app_id.into(),
            obj: vec![0u64; SF_SIZE / 8].into_boxed_slice(),
            created: false,
            acb: 0,
            events: None,
            paused: false,
            verbose,
            stats: std::sync::Arc::new(SmpStats { frame_pts: AtomicI64::new(-1), ..SmpStats::default() }),
            mode: std::env::var("SMP_START_MODE").unwrap_or_else(|_| "rebase".into()),
            info: None,
            start: 0,
            base: None,
            dts_mode: std::env::var("SMP_PTS").map(|v| v == "dts").unwrap_or(false),
            held: std::collections::VecDeque::new(),
            held_bytes: 0,
            error_since: None,
            seek_at: Instant::now(),
            first_video: None,
            pending_seek: None,
            codec_changed: false,
            cur_audio: None,
            deferred_seek: None,
        }
    }

    /// Seek on the pipeline's timeline (from the feeding thread, which
    /// keeps feeding right after: the seek completes once data arrives).
    /// Seek is refused before the load completes: then it waits for it.
    fn start_seek(&mut self, to: Ns, base: Ns) -> Result<(), String> {
        let ms = ((to - base).max(0) / 1_000_000).max(1);
        self.seek_at = Instant::now();
        if self.verbose {
            eprintln!("smp: seek to {:.3} s (timeline origin {:.3} s)", to as f64 / 1e9, base as f64 / 1e9);
        }
        if !self.events.as_ref().map(|e| e.loaded.load(Ordering::SeqCst)).unwrap_or(false) {
            self.deferred_seek = Some(ms);
            return Ok(());
        }
        self.do_seek(ms)
    }

    fn do_seek(&mut self, ms: i64) -> Result<(), String> {
        let c = CString::new(ms.to_string()).unwrap();
        if unsafe { sf_seek(self.api(), c.as_ptr()) } {
            Ok(())
        } else {
            Err(format!("Seek({}) failed", ms))
        }
    }

    pub fn stats(&self) -> std::sync::Arc<SmpStats> {
        self.stats.clone()
    }

    fn api(&mut self) -> *mut c_void {
        self.obj.as_mut_ptr() as *mut c_void
    }

    /// The pipeline's own playtime (units to be confirmed on the TV).
    pub fn playtime(&mut self) -> i64 {
        if !self.created {
            return 0;
        }
        unsafe { sf_current_playtime(self.api()) }
    }

    /// The latest FRAMEREADY pts (ns), -1 before the first.
    pub fn frame_pts(&self) -> i64 {
        self.events.as_ref().map(|e| e.frame_pts.load(Ordering::SeqCst)).unwrap_or(-1)
    }

    /// Decoded-frame events so far (a health check).
    pub fn frames(&self) -> u64 {
        self.events.as_ref().map(|e| e.frames.load(Ordering::Relaxed)).unwrap_or(0)
    }

    fn payload(&self, info: &StreamInfo) -> String {
        let video = match info.video {
            Codec::H265 => "H265",
            _ => "H264",
        };
        let audio = match &info.audio {
            Some(a) if a.codec == Codec::Aac => format!(
                ",\"audio\":\"AAC\"}},\"aacInfo\":{{\"channels\":{},\"format\":\"adts\",\"frequency\":{},\"profile\":2}}",
                a.channels,
                a.rate / 1000
            ),
            Some(a) => format!(",\"audio\":\"AC3\"}},\"ac3PlusInfo\":{{\"channels\":{},\"frequency\":{}}}", a.channels, a.rate / 1000),
            None => "}".into(),
        };
        format!(
            concat!(
                "{{\"args\":[{{\"mediaTransportType\":\"BUFFERSTREAM\",\"option\":{{",
                "\"appId\":\"{app}\",",
                "\"externalStreamingInfo\":{{\"contents\":{{\"codec\":{{\"video\":\"{video}\"{audio},",
                "\"esInfo\":{{\"pauseAtDecodeTime\":true,\"ptsToDecode\":{pts_to_decode},\"seperatedPTS\":true}},",
                "\"format\":\"RAW\",\"provider\":\"Chrome\"}},",
                "\"streamQualityInfo\":true,\"audioSync\":true,\"streamQualityInfoCorruptedFrame\":true,",
                "\"streamQualityInfoNonFlushable\":true,\"restartStreaming\":false,",
                "\"bufferingCtrInfo\":{{\"bufferMaxLevel\":0,\"bufferMinLevel\":0,\"preBufferByte\":0,",
                "\"qBufferLevelAudio\":0,\"qBufferLevelVideo\":0,",
                "\"srcBufferLevelAudio\":{{\"minimum\":1,\"maximum\":262144}},",
                "\"srcBufferLevelVideo\":{{\"minimum\":1,\"maximum\":8388608}}}}}},",
                "\"transmission\":{{\"contentsType\":\"VOD\"}},",
                "\"needAudio\":{need_audio},\"queryPosition\":true,",
                "\"adaptiveStreaming\":{{\"audioOnly\":false,\"maxWidth\":{w},\"maxHeight\":{h},\"maxFrameRate\":{fps}}}",
                "}}}}]}}"
            ),
            app = self.app_id,
            video = video,
            audio = audio,
            need_audio = info.audio.is_some(),
            w = info.width,
            h = info.height,
            fps = info.frame_rate.ceil().max(30.0) as u32,
            pts_to_decode = match std::env::var("SMP_PTS_TO_DECODE").as_deref() {
                Ok("ns") => info.start,
                Ok("ms") => info.start / 1_000_000,
                _ => 0,
            },
        )
    }

    fn teardown(&mut self) {
        if !self.created {
            return;
        }
        unsafe {
            let api = self.api();
            sf_unload(api);
            let mut task: c_long = 0;
            AcbAPI_setState(self.acb, APPSTATE_FOREGROUND, PLAYSTATE_UNLOADED, &mut task);
            sf_drop(api);
            AcbAPI_finalize(self.acb);
            AcbAPI_destroy(self.acb);
        }
        self.created = false;
        // The callback may still be in flight briefly; keep its data alive.
        if let Some(e) = self.events.take() {
            std::mem::forget(e);
        }
    }
}

impl Sink for SmpSink {
    fn open(&mut self, info: &StreamInfo) -> Result<(), String> {
        self.teardown();
        self.info = Some(info.clone());
        unsafe {
            let acb = AcbAPI_create();
            let app = CString::new(self.app_id.clone()).unwrap();
            if acb == 0 || !AcbAPI_initialize(acb, PLAYER_TYPE_MSE, app.as_ptr(), on_acb) {
                return Err("AcbAPI initialize failed".into());
            }
            self.acb = acb;
            let api = self.api();
            sf_new(api, std::ptr::null());
            self.created = true;
            sf_notify_foreground(api);
            let id = sf_media_id(api);
            if id.is_null() {
                return Err("no media id".into());
            }
            AcbAPI_setMediaId(acb, id);
            let events = Box::new(Events {
                api,
                acb,
                hdr: info.hdr,
                loaded: AtomicBool::new(false),
                eos: AtomicBool::new(false),
                frames: AtomicU64::new(0),
                frame_pts: AtomicI64::new(-1),
                frame_at: Mutex::new(Instant::now()),
                errors: Mutex::new(Vec::new()),
                verbose: self.verbose,
                stats: self.stats.clone(),
                paused: AtomicBool::new(false),
            });
            let payload = CString::new(self.payload(info)).unwrap();
            if self.verbose {
                eprintln!("smp: load {}", payload.to_string_lossy());
            }
            let data = &*events as *const Events as *mut c_void;
            self.events = Some(events);
            if !sf_load(api, payload.as_ptr(), on_event, data) {
                return Err("Load failed".into());
            }
            let mut task: c_long = 0;
            AcbAPI_setDisplayWindow(acb, 0, 0, 1920, 1080, true, &mut task);
            self.start = info.start;
            self.base = if self.mode == "rebase" { None } else { Some(0) };
        }
        self.paused = false;
        self.seek_at = Instant::now();
        self.first_video = None;
        self.pending_seek = None;
        self.codec_changed = false;
        self.cur_audio = info.audio.clone();
        self.deferred_seek = None;
        Ok(())
    }

    fn feed(&mut self, u: &Unit) -> Result<Feed, String> {
        if let Some(e) = self.events.as_ref().and_then(|e| e.errors.lock().unwrap().pop()) {
            return Err(format!("pipeline error {}", e));
        }
        if let Some(ms) = self.deferred_seek {
            if !self.events.as_ref().map(|e| e.loaded.load(Ordering::SeqCst)).unwrap_or(false) {
                return Ok(Feed::Full);
            }
            self.deferred_seek = None;
            if self.verbose {
                eprintln!("smp: deferred seek to {} ms", ms);
            }
            self.do_seek(ms)?;
        }
        let base = match self.base {
            Some(b) => b,
            None if u.codec.is_video() => {
                let b = if self.mode == "rebase" { u.dts.min(u.pts) } else { 0 };
                self.base = Some(b);
                self.first_video = Some(u.dts.min(u.pts));
                if self.verbose {
                    eprintln!("smp: timestamps relative to {:.3} s", b as f64 / 1e9);
                }
                if let Some(to) = self.pending_seek.take() {
                    self.start_seek(to, b)?;
                    // Fed after SEEKDONE.
                    return Ok(Feed::Full);
                }
                b
            }
            // Audio waits for the first video unit (it sets the origin).
            None => return Ok(Feed::Full),
        };
        if u.codec.is_video() && self.first_video.is_none() {
            self.first_video = Some(u.pts.min(u.dts));
        }
        if !u.codec.is_video() && self.cur_audio.as_ref().map(|a| a.codec != u.codec).unwrap_or(false) {
            self.codec_changed = true;
            self.cur_audio = crate::demux::ts::audio_format(&u.data).map(|(codec, rate, channels)| crate::sink::AudioInfo { codec, rate, channels });
        }
        // Audio from before the first frame has nothing to play with.
        if !u.codec.is_video() && (u.pts < base || self.first_video.map(|f| u.end() <= f).unwrap_or(false)) {
            self.stats.dropped_audio.fetch_add(1, Ordering::Relaxed);
            return Ok(Feed::Ok);
        }
        // Keep the pipeline's video queue under ~6 MB: at its 8 MB limit it
        // answers BufferFull and pauses itself for seconds.
        let pos = self.position();
        if u.codec.is_video() {
            let ahead: usize = self.held.iter().filter(|h| h.2 && pos.map(|p| h.0 > p).unwrap_or(true)).map(|h| h.1.len()).sum();
            if ahead + u.data.len() > VIDEO_QUEUE_MAX && ahead > 0 {
                return Ok(Feed::Full);
            }
        }
        // Release what has played (with margin), and never hold > 64 MB.
        let played = pos.map(|p| p - 5 * SECOND);
        while let Some((t, d, _)) = self.held.front() {
            if played.map(|p| *t < p).unwrap_or(false) || self.held_bytes > 64 << 20 {
                self.held_bytes -= d.len();
                self.held.pop_front();
            } else {
                break;
            }
        }
        let data = u.data.clone();
        let payload = format!(
            "{{\"bufferAddr\":\"{:p}\",\"bufferSize\":{},\"pts\":{},\"esData\":{}}}",
            data.as_ptr(),
            u.data.len(),
            (if self.dts_mode && u.codec.is_video() { u.dts } else { u.pts } - base).max(0),
            if u.codec.is_video() { 1 } else { 2 }
        );
        let c = CString::new(payload).unwrap();
        let reply = unsafe {
            let mut s = CxxString { ptr: std::ptr::null_mut(), len: 0, buf: [0; 16] };
            sf_feed(&mut s, self.api(), c.as_ptr());
            let text = String::from_utf8_lossy(std::slice::from_raw_parts(s.ptr, s.len)).into_owned();
            if s.ptr != s.buf.as_mut_ptr() {
                cxx_delete(s.ptr as *mut c_void);
            }
            text
        };
        self.held_bytes += data.len();
        self.held.push_back((u.pts, data, u.codec.is_video()));
        if !reply.contains("Error") && !reply.contains("error") {
            self.error_since = None;
        }
        if reply.contains("Ok") {
            if u.codec.is_video() { &self.stats.video } else { &self.stats.audio }.fetch_add(1, Ordering::Relaxed);
            Ok(Feed::Ok)
        } else if reply.contains("BufferFull") {
            self.stats.full.fetch_add(1, Ordering::Relaxed);
            *self.stats.last_reply.lock().unwrap() = reply;
            Ok(Feed::Full)
        } else {
            // Transient around state changes: retry for a while.
            let since = *self.error_since.get_or_insert_with(Instant::now);
            if since.elapsed().as_secs() >= 3 {
                return Err(format!("feed: {}", reply));
            }
            *self.stats.last_reply.lock().unwrap() = reply;
            self.stats.full.fetch_add(1, Ordering::Relaxed);
            Ok(Feed::Full)
        }
    }

    fn position(&mut self) -> Option<Ns> {
        if !self.created || self.pending_seek.is_some() || self.base.is_none() {
            return None;
        }
        // getCurrentPlaytime: the media time on screen, ns ("queryPosition"
        // in the load payload); 0 until playback starts.
        let raw = unsafe { sf_current_playtime(self.api()) };
        self.stats.playtime.store(raw, Ordering::Relaxed);
        if raw > 0 {
            return Some(raw + self.base.unwrap_or(0));
        }
        let e = self.events.as_ref()?;
        let pts = e.frame_pts.load(Ordering::SeqCst);
        if pts < 0 {
            return None;
        }
        // Between FRAMEREADY events the clock runs on (up to half a second).
        let since = if self.paused { 0 } else { (e.frame_at.lock().unwrap().elapsed().as_nanos() as Ns).min(SECOND / 2) };
        Some(pts + since + self.base.unwrap_or(0))
    }

    fn seek(&mut self, to: Ns) -> Result<(), String> {
        // Keep held data alive (the pipeline may still be reading it while it
        // flushes) but stop counting it as queued.
        for h in self.held.iter_mut() {
            h.2 = false;
        }
        // Re-base at the keyframe the seek lands on (the next video unit fed)
        // and seek there: the pipeline's timeline never goes negative.
        if self.codec_changed {
            // After an audio codec change mid-stream the pipeline breaks on
            // the next seek or pause: load it again for the new codec.
            let mut info = self.info.clone().ok_or("seek before open")?;
            info.audio = self.cur_audio.clone().or(info.audio);
            info.start = to;
            let paused = self.paused;
            if self.verbose {
                eprintln!("smp: reloading for {:?} at {:.3} s", info.audio.as_ref().map(|a| a.codec), to as f64 / 1e9);
            }
            self.open(&info)?;
            self.paused = paused;
            if let Some(e) = &self.events {
                e.paused.store(paused, Ordering::SeqCst);
            }
            // A fresh pipeline only loads once it has data, and a seek after
            // that drops what was fed: start at the keyframe instead (up to
            // a segment before `to`).
            return Ok(());
        }
        self.base = None;
        self.first_video = None;
        self.pending_seek = Some(to);
        if let Some(e) = &self.events {
            e.frame_pts.store(-1, Ordering::SeqCst);
            e.eos.store(false, Ordering::SeqCst);
        }
        Ok(())
    }


    fn pause(&mut self) {
        self.paused = true;
        let loaded = self.events.as_ref().map(|e| {
            e.paused.store(true, Ordering::SeqCst);
            e.loaded.load(Ordering::SeqCst)
        });
        if loaded == Some(true) {
            unsafe {
                sf_pause(self.api());
                let mut task: c_long = 0;
                AcbAPI_setState(self.acb, APPSTATE_FOREGROUND, PLAYSTATE_PAUSED, &mut task);
            }
        }
    }

    fn needs_reload(&mut self) -> bool {
        self.codec_changed
    }

    fn play(&mut self) {
        self.paused = false;
        let loaded = self.events.as_ref().map(|e| {
            e.paused.store(false, Ordering::SeqCst);
            e.loaded.load(Ordering::SeqCst)
        });
        if loaded == Some(true) {
            unsafe {
                sf_play(self.api());
                let mut task: c_long = 0;
                AcbAPI_setState(self.acb, APPSTATE_FOREGROUND, PLAYSTATE_PLAYING, &mut task);
            }
        }
        if let Some(e) = &self.events {
            *e.frame_at.lock().unwrap() = Instant::now();
        }
    }

    fn end_of_stream(&mut self) {
        unsafe { sf_push_eos(self.api()) };
    }

    fn ended(&mut self) -> bool {
        self.events.as_ref().map(|e| e.eos.load(Ordering::SeqCst)).unwrap_or(false)
    }

    fn close(&mut self) {
        self.teardown();
    }
}

impl Drop for SmpSink {
    fn drop(&mut self) {
        self.teardown();
    }
}

/// Create LG's player object, read its media id, call Feed once without a
/// loaded pipeline (to exercise the std::string return) and destroy it:
/// checks the C++ calling convention without touching the screen.
pub fn abi_check() -> Result<String, String> {
    let mut obj = vec![0u64; SF_SIZE / 8].into_boxed_slice();
    let api = obj.as_mut_ptr() as *mut c_void;
    unsafe {
        sf_new(api, std::ptr::null());
        let id = sf_media_id(api);
        let id = if id.is_null() { "(null)".to_string() } else { CStr::from_ptr(id).to_string_lossy().into_owned() };
        let payload = CString::new("{\"bufferAddr\":\"0x0\",\"bufferSize\":0,\"pts\":0,\"esData\":1}").unwrap();
        let mut s = CxxString { ptr: std::ptr::null_mut(), len: 0, buf: [0; 16] };
        sf_feed(&mut s, api, payload.as_ptr());
        let reply = String::from_utf8_lossy(std::slice::from_raw_parts(s.ptr, s.len)).into_owned();
        let heap = s.ptr != s.buf.as_mut_ptr();
        if heap {
            cxx_delete(s.ptr as *mut c_void);
        }
        sf_drop(api);
        Ok(format!("media id {:?}, Feed reply {:?} ({} bytes, {})", id, reply, s.len, if heap { "heap" } else { "inline" }))
    }
}

