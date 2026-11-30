//! KinoWatcher's native player as a Luna service (see native/README.md).
//!
//!   luna://<service>/info                       uid, elevated, version
//!   luna://<service>/load {url, audio?, startMs?, quality?, bandwidth?, appId?,
//!     stereoAs51? (stereo AAC dubs handed to the decoder as 5.1)}
//!   luna://<service>/play | pause | stop
//!   luna://<service>/seek {ms}
//!   luna://<service>/setAudio {index}
//!   luna://<service>/setQuality {quality: "auto" | "max:<height>" | <height>}
//!   luna://<service>/setWindow {x, y, w, h}
//!   luna://<service>/status {subscribe: true}   posted on changes, ~4×/s while playing
//!
//! The service name is its install directory's name
//! (/media/developer/apps/usr/palm/services/<name>/player-service). It answers
//! only com.kinowatcher.app (and luna-send from a root shell). The bus starts
//! it on the first call; it stops the pipeline when the web app's status
//! subscription goes away, and exits after 30 s with nothing to do. It runs
//! in the app's jail, which needs /dev/rtkmem for the decoder (the web app
//! fixes the jail once through Homebrew Channel on chips where it's
//! missing); `info` reports the uid and whether the decoder is reachable.
//!
//! Debug log: create /tmp/kwplayer.debug, read /tmp/kwplayer.log; then
//! /tmp/kwplayer.rate (Mbps) caps all downloads, to try the ABR.

#[cfg(target_arch = "arm")]
#[path = "../compat.rs"]
mod compat;

#[cfg(target_arch = "arm")]
mod service {
    use std::ffi::c_void;
    use std::os::raw::c_int;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use player::engine::{Command, Config, Options, Player, Quality, State, Status};
    use player::luna::{Handle, MainLoop, MethodFn};
    use player::smp::SmpSink;
    use serde_json::{json, Value};

    const STATUS: &str = "status";
    const WEB_APP: &str = "com.kinowatcher.app";
    /// The app's full version when built by `npm run package` (KW_VERSION,
    /// scripts/version.mjs), else the crate's.
    const VERSION: &str = match option_env!("KW_VERSION") {
        Some(v) => v,
        None => env!("CARGO_PKG_VERSION"),
    };

    struct Service {
        handle: Handle,
        player: Option<Player>,
        last_status: String,
        loaded_at: Instant,
        unsubscribed_since: Option<Instant>,
        idle_since: Instant,
    }

    static SERVICE: OnceLock<Mutex<Service>> = OnceLock::new();
    static LOOP: OnceLock<MainLoop> = OnceLock::new();

    extern "C" {
        fn geteuid() -> u32;
        fn open(path: *const std::os::raw::c_char, flags: c_int, ...) -> c_int;
        fn dup2(old: c_int, new: c_int) -> c_int;
    }

    fn service() -> std::sync::MutexGuard<'static, Service> {
        SERVICE.get().unwrap().lock().unwrap()
    }

    fn name() -> String {
        if let Ok(n) = std::env::var("KW_SERVICE") {
            return n;
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()))
            .filter(|n| n.contains('.'))
            .unwrap_or_else(|| format!("{}.player", WEB_APP))
    }

    fn error(text: &str) -> Value {
        json!({"returnValue": false, "errorText": text})
    }

    fn ok() -> Value {
        json!({"returnValue": true})
    }

    fn allowed(app: &str, sender: &str) -> bool {
        app == WEB_APP || app.starts_with(&format!("{} ", WEB_APP)) || (app.is_empty() && sender.starts_with("com.webos.lunasend"))
    }

    fn quality(v: &Value) -> Option<Quality> {
        match v {
            Value::Number(n) => n.as_u64().map(|h| Quality::Fixed(h as u32)),
            Value::String(s) if s == "auto" => Some(Quality::Auto),
            Value::String(s) => s.strip_prefix("max:").and_then(|h| h.parse().ok()).map(Quality::Max).or_else(|| s.parse().ok().map(Quality::Fixed)),
            _ => None,
        }
    }

    fn state_name(s: State) -> &'static str {
        match s {
            State::Loading => "loading",
            State::Buffering => "buffering",
            State::Playing => "playing",
            State::Paused => "paused",
            State::Ended => "ended",
            State::Error => "error",
        }
    }

    fn status_json(s: Option<&Status>) -> Value {
        let Some(s) = s else { return json!({"returnValue": true, "state": "idle"}) };
        json!({
            "returnValue": true,
            "state": state_name(s.state),
            "positionMs": (s.position * 1000.0) as i64,
            "durationMs": (s.duration * 1000.0) as i64,
            "bufferedMs": (s.buffered * 1000.0) as i64,
            "variants": s.variants.iter().map(|v| json!({"width": v.width, "height": v.height, "bandwidth": v.bandwidth, "hdr": v.hdr})).collect::<Vec<_>>(),
            "variant": s.variant,
            "audioTracks": s.audio_tracks.iter().map(|t| json!({"name": t.name, "language": t.language, "default": t.default, "codec": t.codec.map(|c| format!("{:?}", c).to_lowercase())})).collect::<Vec<_>>(),
            "audio": s.audio,
            "subtitles": s.subtitles.iter().map(|t| json!({"name": t.name, "language": t.language, "forced": t.forced, "uri": t.uri})).collect::<Vec<_>>(),
            "bandwidth": s.bandwidth as u64,
            "stalls": s.stalls,
            "error": s.error,
            "expired": s.expired,
        })
    }

    fn handle(method: &str, p: &Value, wants_subscription: bool, subscribe: impl FnOnce() -> bool) -> Value {
        let mut sv = service();
        match method {
            "info" => json!({
                "returnValue": true,
                "version": VERSION,
                "uid": unsafe { geteuid() },
                "elevated": unsafe { geteuid() } == 0,
                "decoderAccess": std::fs::File::open("/dev/rtkmem").is_ok(),
            }),
            "load" => {
                let Some(url) = p["url"].as_str() else { return error("missing url") };
                let opts = Options {
                    audio: p["audio"].as_u64().map(|a| a as usize),
                    start: p["startMs"].as_f64().unwrap_or(0.0) / 1000.0,
                    quality: quality(&p["quality"]).unwrap_or(Quality::Auto),
                    bandwidth_hint: p["bandwidth"].as_f64().filter(|b| *b > 0.0),
                    stereo_as_51: p["stereoAs51"].as_bool().unwrap_or(false),
                };
                let app = p["appId"].as_str().unwrap_or(WEB_APP).to_string();
                if let Some(old) = sv.player.take() {
                    drop(sv);
                    old.stop();
                    sv = service();
                }
                eprintln!("service: load {} at {:.1} s", url.split('?').next().unwrap_or(""), opts.start);
                sv.player = Some(Player::start(url, opts, config(), Box::new(SmpSink::new(&app, std::env::var_os("KW_VERBOSE").is_some()))));
                sv.loaded_at = Instant::now();
                sv.unsubscribed_since = None;
                ok()
            }
            "stop" => {
                if let Some(old) = sv.player.take() {
                    drop(sv);
                    old.stop();
                }
                ok()
            }
            "status" => {
                let subscribed = p["subscribe"].as_bool().unwrap_or(false) && wants_subscription && subscribe();
                let mut v = status_json(sv.player.as_ref().map(|p| p.status()).as_ref());
                v["subscribed"] = json!(subscribed);
                v
            }
            _ => {
                let Some(player) = sv.player.as_ref() else { return error("nothing loaded") };
                let cmd = match method {
                    "play" => Command::Play,
                    "pause" => Command::Pause,
                    "seek" => match p["ms"].as_f64() {
                        Some(ms) => Command::Seek(ms / 1000.0),
                        None => return error("missing ms"),
                    },
                    "setAudio" => match p["index"].as_u64() {
                        Some(i) => Command::SetAudio(i as usize),
                        None => return error("missing index"),
                    },
                    "setQuality" => match quality(&p["quality"]) {
                        Some(q) => Command::SetQuality(q),
                        None => return error("bad quality"),
                    },
                    "setWindow" => {
                        let n = |k: &str| p[k].as_i64().map(|v| v as i32);
                        match (n("x"), n("y"), n("w"), n("h")) {
                            (Some(x), Some(y), Some(w), Some(h)) => Command::SetWindow(x, y, w, h),
                            _ => return error("missing x, y, w or h"),
                        }
                    }
                    _ => return error("unknown method"),
                };
                player.command(cmd);
                ok()
            }
        }
    }

    fn dispatch(method: &str, sh: *mut c_void, msg: *mut c_void) -> bool {
        let m = Handle::message(sh, msg);
        let (app, sender) = (m.app_id(), m.sender());
        if !allowed(&app, &sender) {
            m.reply(&error(&format!("{} may not use this service", if app.is_empty() { &sender } else { &app })).to_string());
            return true;
        }
        let payload: Value = serde_json::from_str(&m.payload()).unwrap_or(json!({}));
        let reply = handle(method, &payload, m.wants_subscription(), || m.subscribe(STATUS));
        m.reply(&reply.to_string());
        true
    }

    macro_rules! methods {
        ($($name:literal => $f:ident),*) => {
            $(extern "C" fn $f(sh: *mut c_void, msg: *mut c_void, _ctx: *mut c_void) -> bool { dispatch($name, sh, msg) })*
            const METHODS: &[(&str, MethodFn)] = &[$(($name, $f)),*];
        };
    }

    methods! {
        "info" => m_info, "load" => m_load, "play" => m_play, "pause" => m_pause, "stop" => m_stop,
        "seek" => m_seek, "setAudio" => m_set_audio, "setQuality" => m_set_quality,
        "setWindow" => m_set_window, "status" => m_status
    }

    extern "C" fn on_cancel(_sh: *mut c_void, _msg: *mut c_void, _ctx: *mut c_void) -> bool {
        true
    }

    /// Every 250 ms: post status changes; stop playing when the web app is
    /// gone (no subscriber for 3 s); exit when idle for 30 s.
    extern "C" fn tick(_data: *mut c_void) -> c_int {
        let mut sv = service();
        let status = status_json(sv.player.as_ref().map(|p| p.status()).as_ref());
        let text = status.to_string();
        let subscribers = sv.handle.subscribers(STATUS);
        if text != sv.last_status {
            if subscribers > 0 {
                let mut v = status;
                v["subscribed"] = json!(true);
                sv.handle.post(STATUS, &v.to_string());
            }
            sv.last_status = text;
        }
        if sv.player.is_some() {
            if subscribers == 0 {
                let since = *sv.unsubscribed_since.get_or_insert_with(Instant::now);
                if since.elapsed().as_secs() >= 3 && sv.loaded_at.elapsed().as_secs() >= 5 {
                    eprintln!("service: no subscribers: stopping");
                    if let Some(p) = sv.player.take() {
                        drop(sv);
                        p.stop();
                        sv = service();
                    }
                }
            } else {
                sv.unsubscribed_since = None;
            }
            sv.idle_since = Instant::now();
        } else if subscribers > 0 {
            sv.idle_since = Instant::now();
        } else if sv.idle_since.elapsed().as_secs() >= 30 {
            eprintln!("service: idle: exiting");
            LOOP.get().unwrap().quit();
            return 0;
        }
        1
    }

    /// The engine's settings; in debug mode /tmp/kwplayer.cfg may override
    /// the feed leads ("audio_lead=0.5" lines), for tuning on the TV.
    fn config() -> Config {
        let mut c = Config::default();
        if std::path::Path::new("/tmp/kwplayer.debug").exists() {
            for line in std::fs::read_to_string("/tmp/kwplayer.cfg").unwrap_or_default().lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                let Ok(v) = v.trim().parse::<f64>() else { continue };
                match k.trim() {
                    "video_lead" => c.video_lead = v,
                    "audio_lead" => c.audio_lead = v,
                    "start_lead" => c.start_lead = v,
                    "start_audio_lead" => c.start_audio_lead = v,
                    _ => continue,
                }
                eprintln!("service: {} = {}", k.trim(), v);
            }
        }
        c
    }

    pub fn main() {
        if std::path::Path::new("/tmp/kwplayer.debug").exists() {
            let path = std::ffi::CString::new("/tmp/kwplayer.log").unwrap();
            unsafe {
                let fd = open(path.as_ptr(), 0o1 | 0o100 | 0o2000, 0o644); // O_WRONLY|O_CREAT|O_APPEND
                if fd >= 0 {
                    dup2(fd, 2);
                }
            }
            // Pipeline events and the engine's trace too; and a download
            // cap in Mbps read from /tmp/kwplayer.rate (for the ABR).
            std::env::set_var("KW_VERBOSE", "1");
            std::env::set_var("PLAYER_LOG", "1");
            std::thread::spawn(|| loop {
                let mbps = std::fs::read_to_string("/tmp/kwplayer.rate").ok().and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0);
                let bps = (mbps * 1e6) as u64;
                if player::fetch::RATE_LIMIT.swap(bps, std::sync::atomic::Ordering::Relaxed) != bps {
                    eprintln!("service: download cap {} Mbps", mbps);
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            });
        }
        let name = name();
        eprintln!("service: {} {} starting as uid {}", name, VERSION, unsafe { geteuid() });
        let handle = match Handle::register(&name, METHODS) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("service: {}", e);
                std::process::exit(1);
            }
        };
        handle.on_cancel(on_cancel);
        let _ = SERVICE.set(Mutex::new(Service {
            handle,
            player: None,
            last_status: String::new(),
            loaded_at: Instant::now(),
            unsubscribed_since: None,
            idle_since: Instant::now(),
        }));
        let main_loop = LOOP.get_or_init(MainLoop::new);
        if let Err(e) = main_loop.attach(handle) {
            eprintln!("service: {}", e);
            std::process::exit(1);
        }
        main_loop.every(250, tick);
        main_loop.run();
        if let Some(p) = service().player.take() {
            p.stop();
        }
        eprintln!("service: stopped");
    }
}

fn main() {
    #[cfg(target_arch = "arm")]
    {
        let _ = compat::getauxval(16);
        service::main();
    }
    #[cfg(not(target_arch = "arm"))]
    eprintln!("player-service runs on the TV");
}
