// Probe LG's Starfish media pipeline on webOS 4 from Rust: the path the
// browser's MSE (and so hls.js) uses. Load a BUFFERSTREAM pipeline, feed it
// kino.watch HLS4 segments (HEVC/H.264 video + AAC audio) and count the
// decoded frames it reports (FRAMEREADY events).
//
//   smp-probe play:<dir>[:<start delay s>[:<audio 0|1>[:<hdr 0|1>]]]
//
// Test knobs (environment): SMP_VIDEO_DIRS (more variants, switched per
// segment), SMP_AUDIO2 + SMP_SWITCH_S (second AAC track, joined mid-stream),
// SMP_AUDIO_AHEAD_MS (how far ahead audio is fed), SMP_SEEK=<at>:<to>[:flush].
//
// <dir> holds init.mp4 + v*.m4s (fMP4) or v*.ts video, and a*.ts audio, as
// for ndl-probe. Needs a Luna identity like ndl-probe: run the installed
// binary (com.kinowatcher.smpprobe) as root with APPID set.
//
// Modelled on ss4s's smp-webos4 module (mariotaku/ss4s, MIT).

#[path = "../../ndl-probe/src/compat.rs"]
mod compat;
#[path = "../../ndl-probe/src/mp4.rs"]
mod mp4;
#[path = "../../ndl-probe/src/ts.rs"]
mod ts;

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int, c_long};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The app the pipeline plays for (ACB only keeps a foreground app's
/// pipeline): $SMP_APP_ID, e.g. the web app com.kinowatcher.app, or this probe.
fn app_id() -> String {
    std::env::var("SMP_APP_ID").unwrap_or_else(|_| "com.kinowatcher.smpprobe".into())
}

// ---- FFI: shim over StarfishMediaAPIs (shim/starfish_c.cpp) ----

#[repr(C)]
struct Api {
    _p: [u8; 0],
}

type SfCallback = extern "C" fn(c_int, i64, *const c_char, *mut c_void);

extern "C" {
    fn sf_create(uid: *const c_char) -> *mut Api;
    fn sf_destroy(api: *mut Api);
    fn sf_media_id(api: *mut Api) -> *const c_char;
    fn sf_load(api: *mut Api, payload: *const c_char, cb: SfCallback, data: *mut c_void) -> bool;
    fn sf_feed(api: *mut Api, payload: *const c_char, out: *mut c_char, len: usize) -> usize;
    fn sf_play(api: *mut Api) -> bool;
    fn sf_push_eos(api: *mut Api) -> bool;
    fn sf_unload(api: *mut Api) -> bool;
    fn sf_seek(api: *mut Api, millis: *const c_char) -> bool;
    fn sf_flush(api: *mut Api) -> bool;
    fn sf_notify_foreground(api: *mut Api) -> bool;
    fn sf_current_playtime(api: *mut Api) -> i64;
}

// ---- FFI: AcbAPI (app switching control block: decoder grant, window) ----

type AcbCallback = extern "C" fn(c_long, c_long, c_long, c_long, c_long, *const c_char);

const PLAYER_TYPE_MSE: c_int = 10;
const SINK_TYPE_MAIN: c_int = 0;
const APPSTATE_FOREGROUND: c_int = 1;
const PLAYSTATE_UNLOADED: c_int = 0;
const PLAYSTATE_LOADED: c_int = 1;
const PLAYSTATE_PLAYING: c_int = 2;

extern "C" {
    fn AcbAPI_create() -> c_long;
    fn AcbAPI_initialize(acb: c_long, player_type: c_int, app_id: *const c_char, cb: AcbCallback) -> bool;
    fn AcbAPI_setMediaId(acb: c_long, id: *const c_char) -> bool;
    fn AcbAPI_setSinkType(acb: c_long, sink: c_int) -> bool;
    fn AcbAPI_setState(acb: c_long, app: c_int, play: c_int, task: *mut c_long) -> c_int;
    fn AcbAPI_setDisplayWindow(acb: c_long, x: c_long, y: c_long, w: c_long, h: c_long, full: bool, task: *mut c_long) -> c_int;
    fn AcbAPI_setMediaVideoData(acb: c_long, payload: *const c_char, task: *mut c_long) -> c_int;
    fn AcbAPI_finalize(acb: c_long) -> c_int;
    fn AcbAPI_destroy(acb: c_long);
}

extern "C" fn on_acb(acb: c_long, task: c_long, event: c_long, app: c_long, play: c_long, reply: *const c_char) {
    let r = if reply.is_null() { "".into() } else { unsafe { CStr::from_ptr(reply).to_string_lossy() } };
    println!("  acb: id {} task {} event {} app {} play {} {}", acb, task, event, app, play, r);
}

// ---- pipeline events ----

static FRAMES: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static LOADED: AtomicBool = AtomicBool::new(false);
static EOS: AtomicBool = AtomicBool::new(false);

struct Ctx {
    api: *mut Api,
    acb: c_long,
    hdr: bool,
}

fn event_name(t: c_int) -> &'static str {
    match t {
        0x0 => "FRAMEREADY",
        0x3 => "DURATION",
        0x4 => "VIDEO_INFO",
        0x7 => "AUDIO_INFO",
        0xa => "BUFF_EVENT",
        0xb => "SOURCE_INFO",
        0x11 => "RESOURCE_INFO",
        0x12 => "INT_ERROR",
        0x13 => "STR_ERROR",
        0x16 => "LOADCOMPLETED",
        0x17 => "UNLOADCOMPLETED",
        0x19 => "SEEKDONE",
        0x1a => "PLAYING",
        0x1b => "PAUSED",
        0x1c => "ENDOFSTREAM",
        0x26 => "NEED_DATA",
        0x27 => "ENOUGH_DATA",
        0x2b => "SVP_VDEC_READY",
        0x2c | 0x2e => "BUFFERLOW",
        0x2d => "BUFFERFULL",
        0x30 => "DROPPED_FRAME",
        _ => "?",
    }
}

extern "C" fn on_event(t: c_int, num: i64, s: *const c_char, data: *mut c_void) {
    let ctx = unsafe { &*(data as *const Ctx) };
    let s = if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s).to_string_lossy().into_owned() } };
    match t {
        0x0 => {
            if FRAMES.fetch_add(1, Ordering::Relaxed) == 0 {
                println!("  event FRAMEREADY (first decoded frame) pts {}", num);
            }
            return;
        }
        0x30 => {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        0x26 | 0x27 | 0x2c | 0x2e => return, // noisy flow control
        _ => {}
    }
    println!("  event {:#x} {} num={} {}", t, event_name(t), num, s);
    match t {
        0x16 => {
            // LOADCOMPLETED: tell ACB we're the main, foreground player, then play.
            unsafe {
                let mut task: c_long = 0;
                AcbAPI_setSinkType(ctx.acb, SINK_TYPE_MAIN);
                AcbAPI_setState(ctx.acb, APPSTATE_FOREGROUND, PLAYSTATE_LOADED, &mut task);
                println!("  play: {}", sf_play(ctx.api));
            }
            LOADED.store(true, Ordering::SeqCst);
        }
        0x4 => {
            // VIDEO_INFO: pass to ACB (marking HDR10 if asked), like ss4s.
            let mut info = s.clone();
            if ctx.hdr && !info.contains("hdrType") {
                info = info.replacen("\"video\":{", "\"video\":{\"hdrType\":\"HDR10\",", 1);
            }
            let c = CString::new(info).unwrap();
            let mut task: c_long = 0;
            unsafe { AcbAPI_setMediaVideoData(ctx.acb, c.as_ptr(), &mut task) };
        }
        0x19 => println!("  event SEEKDONE {} {}", num, s),
        0x1c => EOS.store(true, Ordering::SeqCst),
        _ => {}
    }
}

// ---- input ----

/// (pts ns, is_video, data)
type Unit = (u64, bool, Vec<u8>);

fn files(dir: &str, prefix: &str, ext: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|it| it.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(prefix) && n.ends_with(ext)).collect())
        .unwrap_or_default();
    v.sort();
    v.into_iter().map(|n| format!("{}/{}", dir, n)).collect()
}

/// Video codec name for the payload, the largest size and access units.
/// With several comma-separated dirs in $SMP_VIDEO_DIRS (fMP4 variants of one
/// title), segment i comes from variant i % n: a mid-stream quality switch.
fn read_video(dir: &str) -> Result<(&'static str, i32, i32, Vec<Unit>), String> {
    let mut out = Vec::new();
    let init_path = format!("{}/init.mp4", dir);
    if std::path::Path::new(&init_path).exists() {
        let extra = std::env::var("SMP_VIDEO_DIRS").unwrap_or_default();
        let mut dirs: Vec<String> = vec![dir.to_string()];
        dirs.extend(extra.split(',').filter(|d| !d.is_empty()).map(|d| d.to_string()));
        let mut inits = Vec::new();
        for d in &dirs {
            inits.push(mp4::parse_init(&std::fs::read(format!("{}/init.mp4", d)).map_err(|e| e.to_string())?)?);
        }
        let codec = if &inits[0].codec == b"hvc1" || &inits[0].codec == b"hev1" { "H265" } else { "H264" };
        let (w, h) = inits.iter().map(|i| (i.width as i32, i.height as i32)).max().unwrap();
        let count = files(dir, "v", ".m4s").len();
        let mut t: u64 = 0;
        for n in 0..count {
            let v = n % dirs.len();
            let init = &inits[v];
            let f = &files(&dirs[v], "v", ".m4s")[n];
            if dirs.len() > 1 {
                println!("  segment {} at {:.2} s from {} ({}x{})", n + 1, t as f64 / init.timescale as f64, dirs[v], init.width, init.height);
            }
            let samples = mp4::parse_segment(&std::fs::read(f).map_err(|e| e.to_string())?)?;
            for (i, s) in samples.iter().enumerate() {
                let prefix: &[Vec<u8>] = if i == 0 { &init.param_sets } else { &[] };
                out.push((t * 1_000_000_000 / init.timescale as u64, true, mp4::to_annex_b(&s.data, init.nal_len, prefix)));
                t += s.duration as u64;
            }
        }
        Ok((codec, w, h, out))
    } else {
        let mut units = Vec::new();
        for f in files(dir, "v", ".ts") {
            units.extend(ts::video_units(&std::fs::read(&f).map_err(|e| e.to_string())?));
        }
        let base = units.iter().map(|u| u.0).min().unwrap_or(0);
        for (pts, au) in units {
            out.push(((pts - base) * 1_000_000_000 / 90_000, true, au));
        }
        Ok(("H264", 1920, 1080, out))
    }
}

fn adts_dir(dir: &str) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    for f in files(dir, "a", ".ts") {
        if let Ok(b) = std::fs::read(&f) {
            frames.extend(ts::adts_frames(&b));
        }
    }
    frames
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn step(what: &str, ok: bool) -> bool {
    println!("  {}  {}", if ok { "ok  " } else { "FAIL" }, what);
    ok
}

fn play(dir: &str, delay_s: u64, with_audio: bool, hdr: bool) {
    let (codec, w, h, video) = match read_video(dir) {
        Ok(v) => v,
        Err(e) => return println!("video: {}", e),
    };
    // Audio: AAC as ADTS frames (timed by frame count), or AC3 as whole PES
    // packets with their PTS (aligned to the first video PTS of 0).
    let mut audio_units: Vec<(u64, Vec<u8>)> = Vec::new();
    if with_audio {
        for f in files(dir, "a", ".ts") {
            if let Ok(b) = std::fs::read(&f) {
                audio_units.extend(ts::audio_units(&b));
            }
        }
    }
    let ac3 = audio_units.first().map(|u| u.1.starts_with(&[0x0b, 0x77])).unwrap_or(false);
    let (mut rate, mut channels) = (48000u32, 2u32);
    let mut units: Vec<Unit> = video;
    let vcount = units.len();
    if ac3 {
        channels = 6;
        let base = audio_units.iter().map(|u| u.0).min().unwrap_or(0);
        for (pts, data) in audio_units {
            units.push(((pts - base) * 1_000_000_000 / 90_000, false, data));
        }
    } else if with_audio {
        let mut frames = adts_dir(dir);
        if let Some(f) = frames.first() {
            let (r, c) = ts::adts_info(f);
            rate = r;
            channels = c;
        }
        // $SMP_AUDIO2: a second AAC track of the same title; from 10 s on,
        // alternate between the tracks every $SMP_SWITCH_S seconds, joining
        // at a frame boundary (no flush).
        let dir2 = std::env::var("SMP_AUDIO2").unwrap_or_default();
        let mut other_ac3: Vec<(u64, Vec<u8>)> = Vec::new();
        for f in files(&dir2, "a", ".ts") {
            if let Ok(b) = std::fs::read(&f) {
                other_ac3.extend(ts::audio_units(&b));
            }
        }
        if other_ac3.first().map(|u| u.1.starts_with(&[0x0b, 0x77])).unwrap_or(false) {
            // The second track is AC3 while the pipeline is loaded for AAC:
            // a mid-stream codec change. Same alternation, by PTS.
            let every = env_u64("SMP_SWITCH_S", 3) * 1_000_000_000;
            let second = |pts: u64| pts >= 10_000_000_000 && ((pts - 10_000_000_000) / every) % 2 == 0;
            let base = other_ac3.iter().map(|u| u.0).min().unwrap_or(0);
            let mut kept = Vec::new();
            for (i, f) in frames.drain(..).enumerate() {
                let pts = i as u64 * 1024 * 1_000_000_000 / rate as u64;
                if !second(pts) {
                    units.push((pts, false, f.clone()));
                }
                kept.push(f);
            }
            let mut n = 0;
            for (pts, data) in other_ac3 {
                let pts = (pts - base) * 1_000_000_000 / 90_000;
                if second(pts) {
                    units.push((pts, false, data));
                    n += 1;
                }
            }
            println!("  codec change test: {} AC3 units mixed into the AAC stream", n);
        } else if !dir2.is_empty() {
            let other = adts_dir(&dir2);
            let every = env_u64("SMP_SWITCH_S", 3) * 1_000_000_000;
            let mut last = 0;
            for i in 0..frames.len().min(other.len()) {
                let pts = i as u64 * 1024 * 1_000_000_000 / rate as u64;
                let which = if pts < 10_000_000_000 { 0 } else { 1 - ((pts - 10_000_000_000) / every) % 2 };
                if which != last {
                    println!("  audio join at {:.3} s -> track {}", pts as f64 / 1e9, which + 1);
                    last = which;
                }
                if which == 1 {
                    frames[i] = other[i].clone();
                }
            }
        }
        for (i, f) in frames.into_iter().enumerate() {
            units.push((i as u64 * 1024 * 1_000_000_000 / rate as u64, false, f));
        }
    }
    // Feed video up to 3 s ahead of real time and audio $SMP_AUDIO_AHEAD_MS ahead.
    let video_ahead = Duration::from_secs(3);
    let audio_ahead = Duration::from_millis(env_u64("SMP_AUDIO_AHEAD_MS", 3000));
    let lead = |u: &Unit| if u.1 { video_ahead } else { audio_ahead };
    units.sort_by_key(|u| (u.0 as i128) - lead(u).as_nanos() as i128);
    let duration_ns = units.last().map(|u| u.0).unwrap_or(0);
    println!(
        "{} {}x{}: {} video units, {} {} audio units ({} Hz, {} ch), {:.1} s",
        codec, w, h, vcount, units.len() - vcount, if ac3 { "AC3" } else { "AAC" }, rate, channels, duration_ns as f64 / 1e9
    );

    for s in (1..=delay_s).rev() {
        if s % 5 == 0 || s <= 3 {
            println!("starting in {} s", s);
        }
        std::thread::sleep(Duration::from_secs(1));
    }

    let app_id = app_id();
    println!("playing for app {}", app_id);
    let app = CString::new(app_id.clone()).unwrap();
    unsafe {
        let acb = AcbAPI_create();
        if !step(&format!("AcbAPI_create ({})", acb), acb != 0) || !step("AcbAPI_initialize(MSE)", AcbAPI_initialize(acb, PLAYER_TYPE_MSE, app.as_ptr(), on_acb)) {
            return;
        }
        let api = sf_create(std::ptr::null());
        if !step("StarfishMediaAPIs()", !api.is_null()) {
            return;
        }
        sf_notify_foreground(api);
        let media_id = CStr::from_ptr(sf_media_id(api)).to_string_lossy().into_owned();
        println!("  media id {}", media_id);
        let mid = CString::new(media_id).unwrap();
        AcbAPI_setMediaId(acb, mid.as_ptr());

        let audio_codec = if with_audio && ac3 {
            format!(",\"audio\":\"AC3\"}},\"ac3PlusInfo\":{{\"channels\":{},\"frequency\":{}}}", channels, rate / 1000)
        } else if with_audio {
            format!(
                ",\"audio\":\"AAC\"}},\"aacInfo\":{{\"channels\":{},\"format\":\"adts\",\"frequency\":{},\"profile\":2}}",
                channels, rate / 1000
            )
        } else {
            "}".into()
        };
        let payload = format!(
            concat!(
                "{{\"args\":[{{\"mediaTransportType\":\"BUFFERSTREAM\",\"option\":{{",
                "\"appId\":\"{app}\",",
                "\"externalStreamingInfo\":{{\"contents\":{{\"codec\":{{\"video\":\"{codec}\"{audio},",
                "\"esInfo\":{{\"pauseAtDecodeTime\":true,\"ptsToDecode\":0,\"seperatedPTS\":true}},",
                "\"format\":\"RAW\",\"provider\":\"Chrome\"}},",
                "\"streamQualityInfo\":true,\"audioSync\":true,\"streamQualityInfoCorruptedFrame\":true,",
                "\"streamQualityInfoNonFlushable\":true,\"restartStreaming\":false,",
                "\"bufferingCtrInfo\":{{\"bufferMaxLevel\":0,\"bufferMinLevel\":0,\"preBufferByte\":0,",
                "\"qBufferLevelAudio\":0,\"qBufferLevelVideo\":0,",
                "\"srcBufferLevelAudio\":{{\"minimum\":1,\"maximum\":262144}},",
                "\"srcBufferLevelVideo\":{{\"minimum\":1,\"maximum\":8388608}}}}}},",
                "\"transmission\":{{\"contentsType\":\"VOD\"}},",
                "\"needAudio\":{need_audio},\"queryPosition\":false,",
                "\"adaptiveStreaming\":{{\"audioOnly\":false,\"maxWidth\":{w},\"maxHeight\":{h},\"maxFrameRate\":30}}",
                "}}}}]}}"
            ),
            app = app_id, codec = codec, audio = audio_codec, need_audio = with_audio, w = w, h = h
        );
        println!("  load payload {}", payload);
        let ctx = Box::into_raw(Box::new(Ctx { api, acb, hdr }));
        let p = CString::new(payload).unwrap();
        if !step("Load(BUFFERSTREAM)", sf_load(api, p.as_ptr(), on_event, ctx as *mut c_void)) {
            sf_destroy(api);
            AcbAPI_destroy(acb);
            return;
        }
        let mut task: c_long = 0;
        AcbAPI_setDisplayWindow(acb, 0, 0, 1920, 1080, true, &mut task);

        // Feed in timestamp order; the pipeline paces playback by PTS.
        let start = Instant::now();
        let mut fed = 0usize;
        let mut full_waits = 0usize;
        let mut errors = 0usize;
        let mut first_err = String::new();
        let mut reply = [0 as c_char; 256];
        let mut playing_marked = false;
        // $SMP_SEEK=<at s>:<to s>[:flush]: after <at> seconds of playback jump
        // to the first keyframe at or after <to> (Seek, or flush only).
        let seek_env = std::env::var("SMP_SEEK").unwrap_or_default();
        let mut sp = seek_env.split(':');
        let mut seek_at: Option<Duration> = sp.next().and_then(|v| v.parse::<f64>().ok()).map(Duration::from_secs_f64);
        let seek_to = sp.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let seek_flush = sp.next() == Some("flush");
        let is_key = |d: &[u8]| d.len() > 5 && d[..4] == [0, 0, 0, 1] && (d[4] >> 1) & 0x3f == 32;
        let mut skip_before: u64 = 0;
        let mut offset = Duration::ZERO; // position jump added by the seek
        for (pts, is_video, data) in &units {
            if *pts < skip_before {
                continue;
            }
            if let Some(at) = seek_at {
                let lead = if *is_video { video_ahead } else { audio_ahead };
                if Duration::from_nanos(*pts) >= at + lead {
                    // Everything due before the seek moment is fed: wait for it.
                    if let Some(w) = at.checked_sub(start.elapsed()) {
                        std::thread::sleep(w);
                    }
                    let target = units.iter().find(|u| u.1 && u.0 as f64 >= seek_to * 1e9 && is_key(&u.2)).map(|u| u.0).unwrap_or(*pts);
                    let ms = CString::new((target / 1_000_000).to_string()).unwrap();
                    let t0 = Instant::now();
                    let ok = if seek_flush { sf_flush(api) } else { sf_seek(api, ms.as_ptr()) };
                    println!(
                        "  {} at {:.2} s -> {:.3} s: {} ({} ms), playtime {}",
                        if seek_flush { "flush" } else { "Seek" }, start.elapsed().as_secs_f32(), target as f64 / 1e9, ok,
                        t0.elapsed().as_millis(), sf_current_playtime(api)
                    );
                    offset = Duration::from_nanos(target).saturating_sub(start.elapsed());
                    skip_before = target;
                    seek_at = None;
                    if *pts < skip_before {
                        continue;
                    }
                }
            }
            // Don't run further ahead of real time than this kind's lead.
            let lead = if *is_video { video_ahead } else { audio_ahead };
            let ahead = Duration::from_nanos(*pts).checked_sub(start.elapsed() + offset);
            if let Some(a) = ahead {
                if a > lead {
                    std::thread::sleep(a - lead);
                }
            }
            let fp = CString::new(format!(
                "{{\"bufferAddr\":\"{:p}\",\"bufferSize\":{},\"pts\":{},\"esData\":{}}}",
                data.as_ptr(), data.len(), pts, if *is_video { 1 } else { 2 }
            ))
            .unwrap();
            loop {
                sf_feed(api, fp.as_ptr(), reply.as_mut_ptr(), reply.len());
                let r = CStr::from_ptr(reply.as_ptr()).to_string_lossy();
                if r.contains("Ok") {
                    break;
                }
                if r.contains("BufferFull") {
                    full_waits += 1;
                    std::thread::sleep(Duration::from_millis(20));
                    if start.elapsed() > Duration::from_nanos(duration_ns) + Duration::from_secs(20) {
                        break;
                    }
                    continue;
                }
                if errors == 0 {
                    first_err = r.into_owned();
                }
                errors += 1;
                break;
            }
            fed += 1;
            if !playing_marked && LOADED.load(Ordering::SeqCst) {
                AcbAPI_setState(acb, APPSTATE_FOREGROUND, PLAYSTATE_PLAYING, &mut task);
                playing_marked = true;
            }
            if fed % 400 == 0 {
                println!(
                    "  t={:.1}s fed {} / {}, frames decoded {}, playtime {}",
                    start.elapsed().as_secs_f32(), fed, units.len(), FRAMES.load(Ordering::Relaxed), sf_current_playtime(api)
                );
            }
        }
        sf_push_eos(api);
        let deadline = start + Duration::from_nanos(duration_ns) + Duration::from_secs(5);
        while !EOS.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        println!(
            "fed {} units ({} BufferFull waits, {} errors {}), decoded frames {}, dropped {}, eos {}",
            fed, full_waits, errors, first_err, FRAMES.load(Ordering::Relaxed), DROPPED.load(Ordering::Relaxed), EOS.load(Ordering::SeqCst)
        );
        step("Unload", sf_unload(api));
        AcbAPI_setState(acb, APPSTATE_FOREGROUND, PLAYSTATE_UNLOADED, &mut task);
        sf_destroy(api);
        AcbAPI_finalize(acb);
        AcbAPI_destroy(acb);
        drop(Box::from_raw(ctx));
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    // play:<dir>[:<delay>[:<audio>[:<hdr>]]]
    if let Some(rest) = arg.strip_prefix("play:") {
        let mut p = rest.split(':');
        let dir = p.next().unwrap_or("/tmp/kwseg").to_string();
        let delay = p.next().and_then(|v| v.parse().ok()).unwrap_or(15);
        let audio = p.next().map(|v| v == "1").unwrap_or(true);
        let hdr = p.next().map(|v| v == "1").unwrap_or(false);
        play(&dir, delay, audio, hdr);
    } else {
        println!("usage: smp-probe play:<dir>[:<delay s>[:<audio 0|1>[:<hdr 0|1>]]]");
        println!("AT_HWCAP = {:#x}", compat::getauxval(16));
    }
}
