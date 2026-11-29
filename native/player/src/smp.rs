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
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

use crate::demux::nal;
use crate::media::{Codec, Ns, Unit, SECOND};
use crate::sink::{AudioInfo, Feed, Sink, StreamInfo};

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
        dlog!("smp: acb: {}", unsafe { CStr::from_ptr(reply).to_string_lossy() });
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
    /// Audio skipped (already part of a reload), queued in a replay.
    pub skipped_audio: AtomicU64,
    /// Video before a seek target that no picture references, not decoded.
    pub skipped_video: AtomicU64,
    pub replay_queued: AtomicU64,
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
                    dlog!("smp: flow event {:#x} {} {}", t, num, text);
                }
            }
            return;
        }
        _ => {}
    }
    if ev.verbose {
        dlog!("smp: event {:#x} {} {} {}", t, event_name(t), num, text.chars().take(200).collect::<String>());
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

/// A unit fed to the pipeline: its data must stay alive after Feed returns
/// (the pipeline reads it later), and units since the last keyframe are
/// needed again when the pipeline is reloaded for another audio codec.
struct Held {
    unit: Unit,
    /// Fed to the current pipeline timeline (`SmpSink::gen`).
    gen: u64,
}

/// Reloading the pipeline for another audio codec.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Replay {
    /// The new pipeline is fed (it only completes loading once it has data).
    Loading,
    /// Loaded and seeked; the data is fed again (the seek dropped it).
    AfterSeek,
}

pub struct SmpSink {
    app_id: String,
    obj: Box<[u64]>,
    created: bool,
    acb: c_long,
    events: Option<Box<Events>>,
    paused: bool,
    verbose: bool,
    stats: std::sync::Arc<SmpStats>,
    /// What the pipeline was opened with (to reload it).
    info: Option<StreamInfo>,
    /// Media time of the pipeline timeline's 0. Its clock starts at 0 when
    /// loaded (a frame stamped 594 s would show ten minutes later), so
    /// timestamps are fed relative to the first video unit; every seek
    /// re-bases at the keyframe it lands on.
    base: Option<Ns>,
    /// pts of the first video unit on this timeline (audio before it is
    /// dropped: there is nothing to play it with).
    first_video: Option<Ns>,
    /// A seek waiting for the first video unit after it (the new origin).
    pending_seek: Option<Ns>,
    /// A seek (ms on the pipeline's timeline) waiting for the load.
    deferred_seek: Option<i64>,
    held: VecDeque<Held>,
    held_bytes: usize,
    gen: u64,
    error_since: Option<Instant>,
    /// The audio codec the pipeline was loaded with: it decodes no other.
    audio_codec: Option<Codec>,
    /// Units to feed again, audio and video apart (audio goes first: the
    /// queues are separate, and video from the keyframe alone can fill its
    /// queue before the pipeline, which needs audio to load, has any).
    replay: [Vec<Unit>; 2],
    replay_at: [usize; 2],
    replay_phase: Option<Replay>,
    /// Where playback continues after a reload (the new audio's start).
    replay_to: Ns,
    /// Audio up to here went into a reload already.
    skip_audio_to: Option<Ns>,
    /// Video area on screen (x, y, w, h), 1920×1080 coordinates.
    window: (i32, i32, i32, i32),
    /// Where a fresh pipeline should start (the stream starts at the
    /// keyframe before it): reached by a seek once loaded, then a replay.
    start_target: Option<Ns>,
    /// Pictures shown before this aren't needed unless referenced: the
    /// decoder only has to get from the keyframe to the seek target.
    skip_before: Option<Ns>,
    /// The HEVC stream has one temporal sub-layer (its SPS says so).
    single_layer: bool,
}

unsafe impl Send for SmpSink {}

/// Most video bytes queued in the pipeline ahead of the position: at its
/// declared 8 MB limit it answers BufferFull and pauses itself for seconds.
const VIDEO_QUEUE_MAX: usize = 6 << 20;
/// Most bytes kept alive in `held`.
const HELD_MAX: usize = 32 << 20;
/// Most bytes waiting in a replay while the new pipeline loads.
const REPLAY_MAX: usize = 32 << 20;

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
            info: None,
            base: None,
            first_video: None,
            pending_seek: None,
            deferred_seek: None,
            held: VecDeque::new(),
            held_bytes: 0,
            gen: 0,
            error_since: None,
            audio_codec: None,
            replay: [Vec::new(), Vec::new()],
            replay_at: [0, 0],
            replay_phase: None,
            replay_to: 0,
            skip_audio_to: None,
            window: (0, 0, 1920, 1080),
            start_target: None,
            skip_before: None,
            single_layer: false,
        }
    }

    pub fn stats(&self) -> std::sync::Arc<SmpStats> {
        self.stats.clone()
    }

    fn api(&mut self) -> *mut c_void {
        self.obj.as_mut_ptr() as *mut c_void
    }

    fn loaded(&self) -> bool {
        self.events.as_ref().map(|e| e.loaded.load(Ordering::SeqCst)).unwrap_or(false)
    }

    /// Seek on the pipeline's timeline, from the feeding thread, which keeps
    /// feeding right after (the seek completes once data arrives). Seek is
    /// refused before the load completes: then it waits for it.
    fn start_seek(&mut self, to: Ns, base: Ns) -> Result<(), String> {
        let ms = ((to - base).max(0) / 1_000_000).max(1);
        if self.verbose {
            dlog!("smp: seek to {:.3} s (timeline origin {:.3} s)", to as f64 / 1e9, base as f64 / 1e9);
        }
        if !self.loaded() {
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
                "\"esInfo\":{{\"pauseAtDecodeTime\":true,\"ptsToDecode\":0,\"seperatedPTS\":true}},",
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

    /// Hand one unit to the pipeline (timestamps relative to `base`),
    /// keeping its data alive.
    fn feed_unit(&mut self, u: &Unit, base: Ns) -> Result<Feed, String> {
        self.held_bytes += u.data.len();
        self.held.push_back(Held { unit: u.clone(), gen: self.gen });
        if u.codec == Codec::H265 && u.key {
            if let Some(single) = nal::hevc_single_layer(&u.data) {
                self.single_layer = single;
            }
        }
        // Kept in `held` (a reload may need it), but not decoded.
        if u.codec.is_video() && self.skip_before.map(|t| u.pts + u.duration.max(SECOND / 100) <= t).unwrap_or(false) && nal::unreferenced(u.codec, &u.data, self.single_layer) {
            self.stats.skipped_video.fetch_add(1, Ordering::Relaxed);
            return Ok(Feed::Ok);
        }
        let data = &self.held.back().unwrap().unit.data;
        let payload = format!(
            "{{\"bufferAddr\":\"{:p}\",\"bufferSize\":{},\"pts\":{},\"esData\":{}}}",
            data.as_ptr(),
            data.len(),
            (u.pts - base).max(0),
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
        if reply.contains("Ok") {
            self.error_since = None;
            if u.codec.is_video() { &self.stats.video } else { &self.stats.audio }.fetch_add(1, Ordering::Relaxed);
            return Ok(Feed::Ok);
        }
        // Not taken: no need to keep it.
        if let Some(h) = self.held.pop_back() {
            self.held_bytes -= h.unit.data.len();
        }
        self.stats.full.fetch_add(1, Ordering::Relaxed);
        *self.stats.last_reply.lock().unwrap() = reply.clone();
        if reply.contains("BufferFull") {
            self.error_since = None;
            return Ok(Feed::Full);
        }
        // Errors are transient around state changes: retry for a while.
        let since = *self.error_since.get_or_insert_with(Instant::now);
        if since.elapsed().as_secs() >= 3 {
            return Err(format!("feed: {}", reply));
        }
        Ok(Feed::Full)
    }

    /// Release data the pipeline is done with: older timelines once playing,
    /// and everything before the last keyframe that has been shown.
    fn release(&mut self, pos: Option<Ns>) {
        let Some(p) = pos else { return };
        let gen = self.gen;
        let keep_from = self.held.iter().rposition(|h| h.gen == gen && h.unit.codec.is_video() && h.unit.key && h.unit.pts <= p - SECOND);
        let mut i = 0;
        let mut freed = 0;
        self.held.retain(|h| {
            let keep = h.gen == gen && keep_from.map(|k| i >= k).unwrap_or(true);
            i += 1;
            if !keep {
                freed += h.unit.data.len();
            }
            keep
        });
        self.held_bytes -= freed;
        while self.held_bytes > HELD_MAX {
            match self.held.pop_front() {
                Some(h) => self.held_bytes -= h.unit.data.len(),
                None => break,
            }
        }
    }

    /// The first audio of another codec: load the pipeline again for it and
    /// continue where that audio starts, feeding the video from the
    /// keyframe before it (twice: to complete the load, and after the seek).
    fn reload_for(&mut self, a: &Unit) -> Result<(), String> {
        let to = a.pts;
        let gen = self.gen;
        let k = self.held.iter().rposition(|h| h.gen == gen && h.unit.codec.is_video() && h.unit.key && h.unit.pts.min(h.unit.dts) <= to);
        let video: Vec<Unit> = match k {
            Some(k) => self.held.iter().skip(k).filter(|h| h.gen == gen && h.unit.codec.is_video()).map(|h| h.unit.clone()).collect(),
            None => Vec::new(),
        };
        let mut info = self.info.clone().ok_or("reload before open")?;
        info.audio = crate::demux::ts::audio_format(&a.data).map(|(codec, rate, channels)| AudioInfo { codec, rate, channels });
        info.start = to;
        let paused = self.paused;
        if self.verbose {
            dlog!("smp: reloading for {:?} at {:.3} s, {} video units from the keyframe", a.codec, to as f64 / 1e9, video.len());
        }
        self.open(&info)?;
        self.paused = paused;
        if let Some(e) = &self.events {
            e.paused.store(paused, Ordering::SeqCst);
        }
        let origin = video.first().map(|u| u.pts.min(u.dts)).unwrap_or(to);
        self.base = Some(origin);
        self.first_video = Some(origin);
        self.replay = [vec![a.clone()], video];
        self.replay_at = [0, 0];
        self.replay_phase = Some(Replay::Loading);
        self.replay_to = to;
        self.skip_audio_to = Some(to);
        self.skip_before = Some(to);
        Ok(())
    }

    /// Feed the replay; true once it's done.
    fn pump_replay(&mut self) -> Result<bool, String> {
        let base = self.base.unwrap_or(0);
        loop {
            // Loaded: the rest of the first pass would be dropped by the seek.
            if self.replay_phase == Some(Replay::Loading) && self.loaded() {
                self.replay_at = [self.replay[0].len(), self.replay[1].len()];
            }
            if let Some(k) = (0..2).find(|&k| self.replay_at[k] < self.replay[k].len()) {
                let u = self.replay[k][self.replay_at[k]].clone();
                match self.feed_unit(&u, base)? {
                    Feed::Ok => self.replay_at[k] += 1,
                    // Video full: audio may still go in (and vice versa).
                    Feed::Full => {
                        let other = 1 - k;
                        if self.replay_at[other] < self.replay[other].len() {
                            let v = self.replay[other][self.replay_at[other]].clone();
                            if self.feed_unit(&v, base)? == Feed::Ok {
                                self.replay_at[other] += 1;
                                continue;
                            }
                        }
                        return Ok(false);
                    }
                }
                continue;
            }
            match self.replay_phase {
                Some(Replay::Loading) => {
                    if !self.loaded() {
                        return Ok(false);
                    }
                    let ms = ((self.replay_to - base).max(0) / 1_000_000).max(1);
                    if self.verbose {
                        dlog!("smp: reloaded; seek to {} ms and feed {}+{} units again", ms, self.replay[0].len(), self.replay[1].len());
                    }
                    self.do_seek(ms)?;
                    self.gen += 1;
                    self.replay_at = [0, 0];
                    self.replay_phase = Some(Replay::AfterSeek);
                }
                _ => {
                    self.replay = [Vec::new(), Vec::new()];
                    self.replay_phase = None;
                    return Ok(true);
                }
            }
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
                dlog!("smp: load {}", payload.to_string_lossy());
            }
            let data = &*events as *const Events as *mut c_void;
            self.events = Some(events);
            if !sf_load(api, payload.as_ptr(), on_event, data) {
                return Err("Load failed".into());
            }
        }
        let (x, y, w, h) = self.window;
        self.set_window(x, y, w, h);
        self.paused = false;
        self.gen += 1;
        self.base = None;
        self.first_video = None;
        self.pending_seek = None;
        self.deferred_seek = None;
        self.error_since = None;
        self.audio_codec = info.audio.as_ref().map(|a| a.codec);
        self.replay = [Vec::new(), Vec::new()];
        self.replay_phase = None;
        self.skip_audio_to = None;
        self.start_target = (info.start > 0).then_some(info.start);
        self.skip_before = None;
        Ok(())
    }

    fn feed(&mut self, u: &Unit) -> Result<Feed, String> {
        if let Some(e) = self.events.as_ref().and_then(|e| e.errors.lock().unwrap().pop()) {
            return Err(format!("pipeline error {}", e));
        }
        if let Some(ms) = self.deferred_seek {
            if !self.loaded() {
                return Ok(Feed::Full);
            }
            self.deferred_seek = None;
            if self.verbose {
                dlog!("smp: deferred seek to {} ms", ms);
            }
            self.do_seek(ms)?;
        }
        let audio = !u.codec.is_video();
        if audio && self.skip_audio_to.map(|s| u.pts <= s).unwrap_or(false) {
            self.stats.skipped_audio.fetch_add(1, Ordering::Relaxed);
            return Ok(Feed::Ok);
        }
        if audio && self.base.is_some() && self.audio_codec.is_some() && Some(u.codec) != self.audio_codec {
            self.reload_for(u)?;
        }
        match self.replay_phase {
            // The new pipeline loads: everything goes into the replay.
            Some(Replay::Loading) => {
                let bytes: usize = self.replay.iter().flatten().map(|u| u.data.len()).sum();
                if bytes > REPLAY_MAX {
                    return Ok(Feed::Full);
                }
                // Audio ending before the first frame has nothing to play with.
                if audio && self.first_video.map(|f| u.end() <= f).unwrap_or(false) {
                    self.stats.dropped_audio.fetch_add(1, Ordering::Relaxed);
                    return Ok(Feed::Ok);
                }
                let k = if audio { 0 } else { 1 };
                if self.replay[k].last().map(|l| l.pts != u.pts).unwrap_or(true) {
                    self.replay[k].push(u.clone());
                    self.stats.replay_queued.fetch_add(1, Ordering::Relaxed);
                }
                self.pump_replay()?;
                return Ok(Feed::Ok);
            }
            Some(Replay::AfterSeek) => {
                if !self.pump_replay()? {
                    return Ok(Feed::Full);
                }
            }
            None => {}
        }
        let base = match self.base {
            Some(b) => b,
            None if !audio => {
                let b = u.dts.min(u.pts);
                self.base = Some(b);
                self.first_video = Some(b);
                if self.verbose {
                    dlog!("smp: timestamps relative to {:.3} s", b as f64 / 1e9);
                }
                if let Some(to) = self.pending_seek.take() {
                    self.start_seek(to, b)?;
                }
                // A fresh pipeline starting mid-segment: it only loads once
                // it has data, and a seek then drops that data; so collect
                // it, seek once loaded and feed it again (as for a reload).
                if let Some(to) = self.start_target.take().filter(|t| *t > b + SECOND / 2) {
                    if self.verbose {
                        dlog!("smp: start at {:.3} s from the keyframe at {:.3} s", to as f64 / 1e9, b as f64 / 1e9);
                    }
                    self.replay = [Vec::new(), vec![u.clone()]];
                    self.replay_at = [0, 0];
                    self.replay_phase = Some(Replay::Loading);
                    self.replay_to = to;
                    self.skip_before = Some(to);
                    self.pump_replay()?;
                    return Ok(Feed::Ok);
                }
                b
            }
            // Audio waits for the first video unit (it sets the origin).
            None => return Ok(Feed::Full),
        };
        // Audio from before the first frame has nothing to play with.
        if audio && (u.pts < base || self.first_video.map(|f| u.end() <= f).unwrap_or(false)) {
            self.stats.dropped_audio.fetch_add(1, Ordering::Relaxed);
            return Ok(Feed::Ok);
        }
        let pos = self.position();
        if !audio {
            let gen = self.gen;
            let ahead: usize = self.held.iter().filter(|h| h.gen == gen && h.unit.codec.is_video() && pos.map(|p| h.unit.pts > p).unwrap_or(true)).map(|h| h.unit.data.len()).sum();
            if ahead + u.data.len() > VIDEO_QUEUE_MAX && ahead > 0 {
                return Ok(Feed::Full);
            }
        }
        self.release(pos);
        self.feed_unit(u, base)
    }

    fn position(&mut self) -> Option<Ns> {
        if !self.created || self.pending_seek.is_some() {
            return None;
        }
        // Reloading: playback resumes there (and the engine keeps feeding
        // from there, which the new pipeline needs to load).
        if self.replay_phase.is_some() {
            return Some(self.replay_to);
        }
        let base = self.base?;
        // getCurrentPlaytime: the media time on screen, ns ("queryPosition"
        // in the load payload); 0 until playback starts.
        let raw = unsafe { sf_current_playtime(self.api()) };
        self.stats.playtime.store(raw, Ordering::Relaxed);
        (raw > 0).then_some(raw + base)
    }

    fn seek(&mut self, to: Ns) -> Result<(), String> {
        // Data already fed stays alive while the pipeline flushes; the next
        // video unit (the keyframe the seek lands on) becomes the origin.
        self.gen += 1;
        self.start_target = None;
        self.replay = [Vec::new(), Vec::new()];
        self.replay_phase = None;
        self.skip_audio_to = None;
        self.base = None;
        self.first_video = None;
        self.pending_seek = Some(to);
        self.skip_before = Some(to);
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
    }

    fn set_window(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.window = (x, y, w, h);
        if self.created {
            let full = (x, y, w, h) == (0, 0, 1920, 1080);
            let mut task: c_long = 0;
            unsafe { AcbAPI_setDisplayWindow(self.acb, x as c_long, y as c_long, w as c_long, h as c_long, full, &mut task) };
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

