//! The player: a loader thread (playlists, ABR, downloads, demuxing, seeks,
//! dub and quality changes) and a feeder thread that hands units to the
//! sink in time order, a few seconds ahead of the playback position.
//!
//! The loader keeps up to `max_buffer_secs` / `max_buffer_bytes` of video
//! and audio in memory; the feeder gives the sink video `video_lead` and
//! audio `audio_lead` ahead of the position. Everything not yet fed can
//! still change: a dub switch replaces queued audio from the next frame
//! boundary on, a quality change or ABR replacement swaps queued video
//! segments.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::aac;
use crate::abr::{Abr, Ctx, Download, HlsJs, InFlight, Level, Mpc, MpcParams, Queued};
use crate::demux::{mp4, ts};
use crate::fetch::{FetchError, Fetched, Fetcher, Progress};
use crate::hls::{self, Master, Media, Rendition};
use crate::media::{from_secs, secs, Codec, Ns, Unit};
use crate::sink::{AudioInfo, Feed, Sink, StreamInfo};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    Auto,
    /// Adaptive, at most this height.
    Max(u32),
    /// The variant closest to this height, always.
    Fixed(u32),
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Audio track index (into `Status::audio_tracks`); None: the default.
    pub audio: Option<usize>,
    /// Start position, seconds.
    pub start: f64,
    pub quality: Quality,
    /// The last session's throughput estimate, bits per second.
    pub bandwidth_hint: Option<f64>,
    /// Hand stereo AAC frames over as 5.1 (aac.rs), so that switching
    /// between stereo and 5.1 dubs doesn't reset the decoder.
    pub stereo_as_51: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { audio: None, start: 0.0, quality: Quality::Auto, bandwidth_hint: None, stereo_as_51: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbrKind {
    Mpc,
    HlsJs,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Seconds of video handed to the sink ahead of the position.
    pub video_lead: f64,
    /// Seconds of audio handed to the sink ahead of the position (a dub
    /// change is heard after at most this long).
    pub audio_lead: f64,
    /// Seconds of video handed over while the position isn't moving
    /// (start, after a seek or pause, a stall): LG's pipeline only
    /// (re)starts with a deeper queue than it needs to keep playing.
    pub start_lead: f64,
    /// The same for audio (kept short: a dub change joins after it).
    pub start_audio_lead: f64,
    pub max_buffer_secs: f64,
    pub max_buffer_bytes: usize,
    /// The panel's height: never fetch larger variants.
    pub max_height: u32,
    pub abr: AbrKind,
}

impl Default for Config {
    fn default() -> Self {
        Config { video_lead: 3.0, audio_lead: 1.0, start_lead: 10.0, start_audio_lead: 2.0, max_buffer_secs: 600.0, max_buffer_bytes: 64 << 20, max_height: 2160, abr: AbrKind::Mpc }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Seek(f64),
    SetAudio(usize),
    SetQuality(Quality),
    /// Video area on screen, 1920×1080 coordinates.
    SetWindow(i32, i32, i32, i32),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Loading,
    Buffering,
    Playing,
    Paused,
    Ended,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariantInfo {
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub hdr: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub name: String,
    pub language: Option<String>,
    pub default: bool,
    /// Known once the track has been played.
    pub codec: Option<Codec>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubtitleInfo {
    pub name: String,
    pub language: Option<String>,
    pub forced: bool,
    /// The subtitle media playlist (WebVTT segments).
    pub uri: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub state: State,
    pub position: f64,
    pub duration: f64,
    /// Seconds of video in memory ahead of the position.
    pub buffered: f64,
    pub variants: Vec<VariantInfo>,
    /// The variant on screen.
    pub variant: Option<usize>,
    pub audio_tracks: Vec<TrackInfo>,
    pub audio: usize,
    pub subtitles: Vec<SubtitleInfo>,
    /// Throughput estimate, bits per second (worth keeping for next time).
    pub bandwidth: f64,
    pub stalls: usize,
    pub error: Option<String>,
    /// The signed links expired: load a fresh URL at `position`.
    pub expired: bool,
}

impl Default for Status {
    fn default() -> Self {
        Status {
            state: State::Loading,
            position: 0.0,
            duration: 0.0,
            buffered: 0.0,
            variants: Vec::new(),
            variant: None,
            audio_tracks: Vec::new(),
            audio: 0,
            subtitles: Vec::new(),
            bandwidth: 0.0,
            stalls: 0,
            error: None,
            expired: false,
        }
    }
}

// ------------------------------------------------------------ shared state

struct Seg {
    seq: usize,
    variant: Option<usize>,
    start: Ns,
    end: Ns,
    units: VecDeque<Unit>,
    bytes: usize,
    started: bool,
}

impl Seg {
    fn new(seq: usize, variant: Option<usize>, units: Vec<Unit>) -> Seg {
        let start = units.iter().map(|u| u.pts.min(u.dts)).min().unwrap_or(0);
        let end = units.iter().map(|u| u.end()).max().unwrap_or(0);
        let bytes = units.iter().map(|u| u.data.len()).sum();
        Seg { seq, variant, start, end, units: units.into(), bytes, started: false }
    }
}

enum FeedCmd {
    Open(StreamInfo),
    Seek(Ns),
    Pause,
    Play,
    Window(i32, i32, i32, i32),
}

#[derive(Default)]
struct Inner {
    gen: u64,
    video: VecDeque<Seg>,
    audio: VecDeque<Seg>,
    /// No more segments will be queued (until a seek).
    video_done: bool,
    audio_done: bool,
    has_audio: bool,
    /// End time of the last unit handed to the feeder.
    fed_video_end: Option<Ns>,
    fed_audio_end: Option<Ns>,
    position: Option<Ns>,
    /// Where playback (re)starts: the start position or a seek target.
    anchor: Ns,
    bytes: usize,
    cmds: VecDeque<FeedCmd>,
    stop: bool,
    eos_sent: bool,
    /// (segment start, variant) of video segments as they were fed.
    shown: VecDeque<(Ns, Option<usize>)>,
}

impl Inner {
    fn pos(&self) -> Ns {
        self.position.unwrap_or(self.anchor)
    }

    fn video_end(&self) -> Ns {
        self.video.back().map(|s| s.end).or(self.fed_video_end).unwrap_or(self.anchor)
    }

    fn audio_end(&self) -> Ns {
        self.audio.back().map(|s| s.end).or(self.fed_audio_end).unwrap_or(self.anchor)
    }

    fn clear(&mut self) {
        self.video.clear();
        self.audio.clear();
        self.bytes = 0;
        self.video_done = false;
        self.audio_done = false;
        self.fed_video_end = None;
        self.fed_audio_end = None;
        self.position = None;
        self.eos_sent = false;
        self.shown.clear();
    }
}

struct Shared {
    inner: Mutex<Inner>,
    cv: Condvar,
    status: Mutex<Status>,
    /// Abort the current download now (seek, stop).
    cancel: AtomicBool,
    /// Abort it unless it's about to finish (dub or quality change).
    soon: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap()
    }

    fn fail(&self, msg: String, expired: bool) {
        let mut s = self.status();
        s.state = State::Error;
        s.error = Some(msg);
        s.expired = expired;
    }
}

// ------------------------------------------------------------------ player

pub struct Player {
    shared: Arc<Shared>,
    cmds: Sender<Command>,
    threads: Vec<JoinHandle<()>>,
}

impl Player {
    pub fn start(master_url: &str, opts: Options, config: Config, sink: Box<dyn Sink>) -> Player {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner { anchor: from_secs(opts.start.max(0.0)), ..Inner::default() }),
            cv: Condvar::new(),
            status: Mutex::new(Status::default()),
            cancel: AtomicBool::new(false),
            soon: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let feeder = {
            let sh = shared.clone();
            let cfg = config.clone();
            std::thread::Builder::new().name("feeder".into()).spawn(move || feeder(sh, sink, cfg)).unwrap()
        };
        let loader = {
            let sh = shared.clone();
            let url = master_url.to_string();
            std::thread::Builder::new()
                .name("loader".into())
                .spawn(move || {
                    let mut l = Loader::new(sh.clone(), config, opts, rx);
                    if let Err(e) = l.run(&url) {
                        sh.fail(e.to_string(), matches!(e, FetchError::Expired(_)));
                        l.idle();
                    }
                    let mut i = sh.lock();
                    i.stop = true;
                    sh.cv.notify_all();
                })
                .unwrap()
        };
        Player { shared, cmds: tx, threads: vec![loader, feeder] }
    }

    pub fn command(&self, c: Command) {
        // Pause and play go straight to the feeder: the loader may be busy
        // with a download for a second or more.
        match c {
            Command::Pause | Command::Play | Command::SetWindow(..) => {
                let mut i = self.shared.lock();
                i.cmds.push_back(match c {
                    Command::Pause => FeedCmd::Pause,
                    Command::Play => FeedCmd::Play,
                    Command::SetWindow(x, y, w, h) => FeedCmd::Window(x, y, w, h),
                    _ => unreachable!(),
                });
                self.shared.cv.notify_all();
                return;
            }
            _ => {}
        }
        match c {
            Command::Seek(_) | Command::Stop => self.shared.cancel.store(true, Ordering::SeqCst),
            Command::SetAudio(_) | Command::SetQuality(_) => self.shared.soon.store(true, Ordering::SeqCst),
            _ => {}
        }
        let _ = self.cmds.send(c);
    }

    pub fn status(&self) -> Status {
        self.shared.status().clone()
    }

    pub fn stop(mut self) {
        self.command(Command::Stop);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if !self.threads.is_empty() {
            self.shared.cancel.store(true, Ordering::SeqCst);
            let _ = self.cmds.send(Command::Stop);
            for t in self.threads.drain(..) {
                let _ = t.join();
            }
        }
    }
}

// ------------------------------------------------------------------ feeder

/// The next unit of one stream if it's due: video by decode time up to
/// `video_lead` ahead, audio up to `audio_lead` ahead.
fn pick(i: &mut Inner, cfg: &Config, starting: bool, video: bool) -> Option<Unit> {
    let base = i.pos();
    let lead = match (video, starting) {
        (true, true) => cfg.video_lead.max(cfg.start_lead),
        (true, false) => cfg.video_lead,
        (false, true) => cfg.audio_lead.max(cfg.start_audio_lead),
        (false, false) => cfg.audio_lead,
    };
    let queue = if video { &i.video } else { &i.audio };
    let t = queue.front().and_then(|s| s.units.front()).map(|u| if video { u.dts } else { u.pts })?;
    if t > base + from_secs(lead) {
        return None;
    }
    let queue = if video { &mut i.video } else { &mut i.audio };
    let seg = queue.front_mut().unwrap();
    let first = !seg.started;
    seg.started = true;
    let (start, variant) = (seg.start, seg.variant);
    let u = seg.units.pop_front().unwrap();
    seg.bytes -= u.data.len();
    if seg.units.is_empty() {
        queue.pop_front();
    }
    i.bytes -= u.data.len();
    if video {
        i.fed_video_end = Some(i.fed_video_end.map_or(u.end(), |e| e.max(u.end())));
        if first {
            i.shown.push_back((start, variant));
            if i.shown.len() > 64 {
                i.shown.pop_front();
            }
        }
    } else {
        i.fed_audio_end = Some(u.end());
    }
    Some(u)
}

fn feeder(sh: Arc<Shared>, mut sink: Box<dyn Sink>, cfg: Config) {
    let mut opened = false;
    let mut paused = false;
    let mut ended = false;
    // The next unit of each stream, taken from the queue but not yet
    // accepted by the sink: (generation, unit). Video and audio go in time
    // order, but one held back (sink full) doesn't block the other.
    let mut pending: [Option<(u64, Unit)>; 2] = [None, None];
    let mut last_status = Instant::now() - Duration::from_secs(1);
    let mut last_pos: Option<(Ns, Instant)> = None;
    let mut stalled = false;
    // When the position last moved (for the start lead).
    let mut moved: Option<(Ns, Instant)> = None;
    loop {
        let (cmds, stop) = {
            let mut i = sh.lock();
            (i.cmds.drain(..).collect::<Vec<_>>(), i.stop)
        };
        if stop {
            sink.close();
            return;
        }
        for c in cmds {
            match c {
                FeedCmd::Open(info) => {
                    if let Err(e) = sink.open(&info) {
                        sh.fail(format!("open: {}", e), false);
                    }
                    opened = true;
                }
                FeedCmd::Seek(t) => {
                    pending = [None, None];
                    ended = false;
                    last_pos = None;
                    if let Err(e) = sink.seek(t) {
                        sh.fail(format!("seek: {}", e), false);
                    }
                }
                FeedCmd::Pause => {
                    paused = true;
                    sink.pause();
                }
                FeedCmd::Play => {
                    paused = false;
                    sink.play();
                }
                FeedCmd::Window(x, y, w, h) => sink.set_window(x, y, w, h),
            }
        }
        let pos = if opened { sink.position() } else { None };
        match (pos, moved) {
            (Some(p), Some((q, _))) if p == q => {}
            (Some(p), _) => moved = Some((p, Instant::now())),
            (None, _) => moved = None,
        }
        let starting = !paused && moved.map(|(_, t)| t.elapsed() > Duration::from_millis(300)).unwrap_or(true);
        let mut fed = false;
        let mut full = false;
        if opened {
            let mut send_eos = false;
            {
                let mut i = sh.lock();
                i.position = pos;
                for (k, video) in [(0, true), (1, false)] {
                    if pending[k].as_ref().map(|p| p.0 != i.gen).unwrap_or(false) {
                        pending[k] = None;
                    }
                    if pending[k].is_none() {
                        pending[k] = pick(&mut i, &cfg, starting, video).map(|u| (i.gen, u));
                    }
                }
                if pending.iter().all(|p| p.is_none()) && !i.eos_sent && i.video_done && i.video.is_empty() && (!i.has_audio || (i.audio_done && i.audio.is_empty())) {
                    i.eos_sent = true;
                    send_eos = true;
                }
            }
            if send_eos {
                sink.end_of_stream();
            }
            // Earlier one first; if the sink refuses it, try the other.
            let time = |p: &Option<(u64, Unit)>| p.as_ref().map(|(_, u)| if u.codec.is_video() { u.dts } else { u.pts });
            let order = match (time(&pending[0]), time(&pending[1])) {
                (Some(v), Some(a)) if a < v => [1, 0],
                _ => [0, 1],
            };
            for k in order {
                let Some((g, u)) = pending[k].take() else { continue };
                match sink.feed(&u) {
                    Ok(Feed::Ok) => {
                        fed = true;
                        break;
                    }
                    Ok(Feed::Full) => {
                        pending[k] = Some((g, u));
                        full = true;
                    }
                    Err(e) => {
                        sh.fail(format!("feed: {}", e), false);
                        break;
                    }
                }
            }
            if !ended && sink.ended() {
                ended = true;
            }
        }
        if last_status.elapsed() >= Duration::from_millis(100) {
            if std::env::var_os("PLAYER_LOG").is_some() && last_status.elapsed() >= Duration::from_millis(100) {
                let i = sh.lock();
                let front = |q: &VecDeque<Seg>| q.front().and_then(|s| s.units.front()).map(|u| format!("{:.3}", secs(u.pts)));
                let pend = |k: usize| pending[k].as_ref().map(|p| format!("{:.3}", secs(p.1.pts)));
                eprintln!(
                    "feeder: pos {:?} starting {} | video front {:?} pending {:?} | audio front {:?} pending {:?} segs {} fed_end {:?}",
                    pos.map(secs),
                    starting,
                    front(&i.video),
                    pend(0),
                    front(&i.audio),
                    pend(1),
                    i.audio.len(),
                    i.fed_audio_end.map(secs)
                );
            }
            last_status = Instant::now();
            // A position that stops moving while playing is a stall.
            let now = Instant::now();
            let moving = match (pos, last_pos) {
                (Some(p), Some((q, t))) if p == q => now.duration_since(t) < Duration::from_millis(400),
                (Some(p), _) => {
                    last_pos = Some((p, now));
                    true
                }
                (None, _) => false,
            };
            let (variant, buffered) = {
                let i = sh.lock();
                let p = i.pos();
                let v = i.shown.iter().rev().find(|s| s.0 <= p + 1).or(i.shown.front()).and_then(|s| s.1);
                (v, secs((i.video_end() - p).max(0)))
            };
            let mut s = sh.status();
            if s.state != State::Error {
                let state = if ended {
                    State::Ended
                } else if paused {
                    State::Paused
                } else if pos.is_some() && moving {
                    State::Playing
                } else if s.state == State::Loading && pos.is_none() {
                    State::Loading
                } else {
                    State::Buffering
                };
                if state == State::Buffering && s.state == State::Playing && !stalled {
                    s.stalls += 1;
                    stalled = true;
                }
                if state == State::Playing {
                    stalled = false;
                }
                s.state = state;
            }
            if let Some(p) = pos {
                s.position = secs(p);
            }
            s.variant = variant;
            s.buffered = buffered;
        }
        if !fed {
            let i = sh.lock();
            if i.cmds.is_empty() && !i.stop {
                let wait = if full { 10 } else { 20 };
                let _ = sh.cv.wait_timeout(i, Duration::from_millis(wait)).unwrap();
            }
        }
    }
}

// ------------------------------------------------------------------ loader

#[derive(PartialEq)]
enum Flow {
    Continue,
    Stop,
}

struct Loader {
    sh: Arc<Shared>,
    cfg: Config,
    opts: Options,
    cmds: Receiver<Command>,
    fetcher: Fetcher,
    master: Master,
    levels: Vec<Level>,
    video_lists: Vec<Option<Media>>,
    inits: Vec<Option<mp4::Init>>,
    tracks: Vec<Rendition>,
    audio_lists: HashMap<usize, Media>,
    audio: usize,
    /// Audio comes muxed in the video segments (no audio renditions).
    muxed_audio: bool,
    abr: Box<dyn Abr>,
    quality: Quality,
    next_video: usize,
    next_audio: usize,
    /// Set by a start or seek: the first audio fetched must cover it.
    audio_from: Option<f64>,
    last_level: Option<usize>,
    gen: u64,
    opened: bool,
    audio_bits: f64,
    audio_secs: f64,
}

/// Outcome of a download that may be abandoned for a lower level.
enum Got {
    Data(Fetched),
    Lower(usize),
}

impl Loader {
    fn new(sh: Arc<Shared>, cfg: Config, opts: Options, cmds: Receiver<Command>) -> Loader {
        let abr: Box<dyn Abr> = match cfg.abr {
            AbrKind::Mpc => Box::new(Mpc::new(MpcParams::default(), opts.bandwidth_hint)),
            AbrKind::HlsJs => Box::new(HlsJs::new()),
        };
        let quality = opts.quality;
        Loader {
            sh,
            cfg,
            opts,
            cmds,
            fetcher: Fetcher::new(),
            master: Master::default(),
            levels: Vec::new(),
            video_lists: Vec::new(),
            inits: Vec::new(),
            tracks: Vec::new(),
            audio_lists: HashMap::new(),
            audio: 0,
            muxed_audio: false,
            abr,
            quality,
            next_video: 0,
            next_audio: 0,
            audio_from: None,
            last_level: None,
            gen: 0,
            opened: false,
            audio_bits: 0.0,
            audio_secs: 0.0,
        }
    }

    /// After a fatal error: keep answering until stopped.
    fn idle(&mut self) {
        loop {
            match self.cmds.recv() {
                Ok(Command::Stop) | Err(_) => return,
                Ok(Command::Pause) => self.sh.lock().cmds.push_back(FeedCmd::Pause),
                Ok(Command::Play) => self.sh.lock().cmds.push_back(FeedCmd::Play),
                Ok(_) => {}
            }
        }
    }

    fn get_text(&self, url: &str) -> Result<(String, String), FetchError> {
        let mut tries = 0;
        loop {
            match self.fetcher.get_text(url) {
                Err(FetchError::Network(e)) if tries < 3 => {
                    tries += 1;
                    eprintln!("player: {} (retry {})", e, tries);
                    std::thread::sleep(Duration::from_secs(1 << tries));
                }
                r => return r,
            }
        }
    }

    fn timeline(&self) -> &Media {
        self.video_lists.iter().flatten().next().expect("a video playlist")
    }

    fn audio_list(&self) -> Option<&Media> {
        self.audio_lists.get(&self.audio)
    }

    fn ensure_video_list(&mut self, level: usize) -> Result<(), FetchError> {
        if self.video_lists[level].is_none() {
            let (text, url) = self.get_text(&self.master.variants[level].uri)?;
            let m = hls::parse_media(&text, &url).map_err(FetchError::Network)?;
            if let Some(t) = self.video_lists.iter().flatten().next() {
                if t.segments.len() != m.segments.len() {
                    eprintln!("player: variant {} has {} segments, not {}", level, m.segments.len(), t.segments.len());
                }
            }
            self.video_lists[level] = Some(m);
        }
        Ok(())
    }

    fn ensure_init(&mut self, level: usize) -> Result<(), FetchError> {
        let Some((uri, range)) = self.video_lists[level].as_ref().and_then(|m| m.map.clone()) else { return Ok(()) };
        if self.inits[level].is_none() {
            let f = self.fetch_plain(&uri, range.as_ref())?;
            self.inits[level] = Some(mp4::parse_init(&f.data).map_err(FetchError::Network)?);
        }
        Ok(())
    }

    fn ensure_audio_list(&mut self, track: usize) -> Result<(), FetchError> {
        if !self.audio_lists.contains_key(&track) {
            let uri = self.tracks[track].uri.clone().ok_or_else(|| FetchError::Network("audio track without URI".into()))?;
            let (text, url) = self.get_text(&uri)?;
            self.audio_lists.insert(track, hls::parse_media(&text, &url).map_err(FetchError::Network)?);
        }
        Ok(())
    }

    /// A download that only a seek or stop interrupts, with retries.
    fn fetch_plain(&self, url: &str, range: Option<&hls::ByteRange>) -> Result<Fetched, FetchError> {
        let mut tries = 0;
        loop {
            let sh = self.sh.clone();
            match self.fetcher.get(url, range, move |_| !sh.cancel.load(Ordering::SeqCst)) {
                Err(FetchError::Network(e)) if tries < 3 => {
                    tries += 1;
                    eprintln!("player: {} (retry {})", e, tries);
                    std::thread::sleep(Duration::from_secs(1 << tries));
                }
                r => return r,
            }
        }
    }

    /// Highest level allowed by the panel and the quality setting.
    fn max_level(&self) -> usize {
        let cap = match self.quality {
            Quality::Max(h) => h.min(self.cfg.max_height),
            _ => self.cfg.max_height,
        };
        self.levels.iter().rposition(|l| l.height <= cap).unwrap_or(0)
    }

    fn fixed_level(&self) -> Option<usize> {
        match self.quality {
            Quality::Fixed(h) => (0..self.levels.len()).filter(|&l| self.levels[l].height <= self.cfg.max_height.max(self.levels[0].height)).min_by_key(|&l| (self.levels[l].height as i64 - h as i64).abs()),
            _ => None,
        }
    }

    fn snapshot(&self) -> (Ns, Ns, Ns, usize, bool) {
        let i = self.sh.lock();
        (i.pos(), i.video_end(), i.audio_end(), i.bytes, i.position.is_none())
    }

    fn audio_bps(&self) -> f64 {
        if self.audio_secs > 0.0 {
            self.audio_bits / self.audio_secs
        } else {
            256_000.0
        }
    }

    /// An ABR decision with the current context.
    fn decide<T>(&mut self, next: &[f64], buffer: f64, starting: bool, f: impl FnOnce(&mut dyn Abr, &Ctx) -> T) -> T {
        let ctx = Ctx {
            levels: &self.levels,
            next,
            buffer,
            buffer_max: self.cfg.max_buffer_secs,
            last: self.last_level,
            max_level: self.max_level(),
            audio_bps: self.audio_bps(),
            starting,
        };
        f(self.abr.as_mut(), &ctx)
    }

    fn next_durations(&self, from: usize) -> Vec<f64> {
        let t = self.timeline();
        t.segments.iter().skip(from).take(5).map(|s| s.duration).collect()
    }

    fn run(&mut self, url: &str) -> Result<(), FetchError> {
        let (text, master_url) = self.get_text(url)?;
        self.master = hls::parse_master(&text, &master_url).map_err(FetchError::Network)?;
        self.levels = self.master.variants.iter().map(|v| Level { bandwidth: v.bandwidth as f64, height: v.height }).collect();
        self.video_lists = vec![None; self.levels.len()];
        self.inits = vec![None; self.levels.len()];
        self.tracks = self.master.audio_tracks().into_iter().cloned().collect();
        self.muxed_audio = self.tracks.is_empty();
        self.audio = match self.opts.audio {
            Some(a) if a < self.tracks.len() => a,
            _ => self.tracks.iter().position(|t| t.default).unwrap_or(0),
        };
        {
            let mut s = self.sh.status();
            s.variants = self
                .master
                .variants
                .iter()
                .map(|v| VariantInfo { width: v.width, height: v.height, bandwidth: v.bandwidth, hdr: matches!(v.video_range.as_deref(), Some("PQ") | Some("HLG")) })
                .collect();
            s.audio_tracks = self.tracks.iter().map(|t| TrackInfo { name: t.name.clone(), language: t.language.clone(), default: t.default, codec: None }).collect();
            s.audio = self.audio;
            s.subtitles = self
                .master
                .subtitle_tracks()
                .into_iter()
                .map(|r| SubtitleInfo { name: r.name.clone(), language: r.language.clone(), forced: r.forced, uri: r.uri.clone() })
                .collect();
        }
        // The lowest variant's playlist is the timeline (kino.watch's
        // variants share segment boundaries).
        self.ensure_video_list(0)?;
        if !self.muxed_audio {
            self.ensure_audio_list(self.audio)?;
        }
        self.sh.lock().has_audio = true;
        self.sh.status().duration = self.timeline().duration();
        // Fetch from the segment holding the start position; the sink
        // starts at its keyframe and gets to the position itself.
        let start = self.opts.start.max(0.0);
        self.sh.lock().anchor = from_secs(start);
        self.sh.status().position = start;
        self.position_at(start);

        loop {
            if self.handle_commands()? == Flow::Stop {
                return Ok(());
            }
            let (pos, v_end, a_end, bytes, starting) = self.snapshot();
            let n_video = self.timeline().segments.len();
            let n_audio = if self.muxed_audio { 0 } else { self.audio_list().map(|m| m.segments.len()).unwrap_or(0) };
            let max_secs = from_secs(self.cfg.max_buffer_secs);
            let room = bytes < self.cfg.max_buffer_bytes;
            // The cap never starves playback: under 10 s ahead, fetch anyway.
            let want_video = self.next_video < n_video && v_end - pos < max_secs && (room || v_end - pos < from_secs(10.0));
            // Audio is small: the memory cap never holds it back while it is
            // behind the video (after a dub change it restarts from the
            // position while the video is minutes ahead).
            let want_audio = self.next_audio < n_audio && a_end - pos < max_secs && (room || a_end < v_end);
            if want_audio && (!want_video || a_end <= v_end) {
                self.fetch_audio()?;
            } else if want_video {
                self.fetch_video(secs(v_end - pos).max(0.0), starting)?;
            } else {
                if !self.try_replace()? {
                    match self.cmds.recv_timeout(Duration::from_millis(100)) {
                        Ok(c) => {
                            if self.handle(c)? == Flow::Stop {
                                return Ok(());
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return Ok(()),
                    }
                }
            }
            self.maybe_open();
        }
    }

    fn position_at(&mut self, t: f64) {
        self.next_video = self.timeline().segment_at(t);
        self.next_audio = self.audio_list().map(|m| m.segment_at(t)).unwrap_or(0);
        self.audio_from = Some(t);
    }

    fn handle_commands(&mut self) -> Result<Flow, FetchError> {
        while let Ok(c) = self.cmds.try_recv() {
            if self.handle(c)? == Flow::Stop {
                return Ok(Flow::Stop);
            }
        }
        self.sh.soon.store(false, Ordering::SeqCst);
        Ok(Flow::Continue)
    }

    fn handle(&mut self, c: Command) -> Result<Flow, FetchError> {
        match c {
            Command::Stop => return Ok(Flow::Stop),
            Command::Pause => self.sh.lock().cmds.push_back(FeedCmd::Pause),
            Command::Play => self.sh.lock().cmds.push_back(FeedCmd::Play),
            Command::Seek(t) => self.seek(t),
            Command::SetAudio(a) => self.switch_audio(a)?,
            Command::SetQuality(q) => self.set_quality(q),
            Command::SetWindow(..) => {}
        }
        self.sh.cancel.store(false, Ordering::SeqCst);
        self.sh.cv.notify_all();
        Ok(Flow::Continue)
    }

    fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, (self.timeline().duration() - 0.5).max(0.0));
        self.gen += 1;
        {
            let mut i = self.sh.lock();
            i.gen = self.gen;
            i.clear();
            i.anchor = from_secs(t);
            if self.opened {
                i.cmds.push_back(FeedCmd::Seek(from_secs(t)));
            }
        }
        self.position_at(t);
        let mut s = self.sh.status();
        s.position = t;
        if s.state != State::Error && s.state != State::Paused {
            s.state = State::Buffering;
        }
    }

    fn set_quality(&mut self, q: Quality) {
        if q == self.quality {
            return;
        }
        self.quality = q;
        if q == Quality::Auto {
            return;
        }
        // Drop queued video that doesn't fit, so the change shows soon: keep
        // the segment being fed and refetch from the next one.
        let max = self.fixed_level().unwrap_or_else(|| self.max_level());
        let fixed = self.fixed_level();
        let mut i = self.sh.lock();
        let keep = i.video.iter().take_while(|s| s.started).count();
        let first_bad = i.video.iter().skip(keep).position(|s| s.variant.map(|v| v > max || fixed.map(|f| f != v).unwrap_or(false)).unwrap_or(false));
        if let Some(n) = first_bad {
            let cut = keep + n;
            let seq = i.video[cut].seq;
            let dropped: usize = i.video.iter().skip(cut).map(|s| s.bytes).sum();
            i.video.truncate(cut);
            i.bytes -= dropped;
            i.video_done = false;
            self.next_video = seq;
        }
    }

    fn maybe_open(&mut self) {
        if self.opened {
            return;
        }
        let mut i = self.sh.lock();
        let Some(v) = i.video.front().and_then(|s| s.units.front()) else { return };
        let audio = match i.audio.front().and_then(|s| s.units.front()) {
            Some(a) => ts::audio_format(&a.data).map(|(codec, rate, channels)| AudioInfo { codec, rate, channels }),
            None if self.audio_list().map(|m| m.segments.is_empty()).unwrap_or(false) => None,
            None => return,
        };
        let video = v.codec;
        let top = self.master.variants.iter().filter(|v| v.height <= self.cfg.max_height).last().or(self.master.variants.first());
        let info = StreamInfo {
            video,
            width: top.map(|v| v.width).unwrap_or(1920),
            height: top.map(|v| v.height).unwrap_or(1080),
            frame_rate: top.and_then(|v| v.frame_rate).unwrap_or(24.0),
            hdr: top.map(|v| matches!(v.video_range.as_deref(), Some("PQ") | Some("HLG"))).unwrap_or(false),
            audio,
            start: i.anchor,
        };
        i.has_audio = info.audio.is_some();
        i.cmds.push_back(FeedCmd::Open(info));
        self.opened = true;
        self.sh.cv.notify_all();
    }

    fn push(&mut self, video: bool, seg: Seg, last_of: usize) {
        let mut i = self.sh.lock();
        if i.gen != self.gen {
            return;
        }
        i.bytes += seg.bytes;
        if video {
            i.video.push_back(seg);
            i.video_done = self.next_video >= last_of;
        } else {
            i.audio.push_back(seg);
            i.audio_done = self.next_audio >= last_of;
        }
        self.sh.cv.notify_all();
    }

    /// Download a video segment at `level`, abandoning it for a lower level
    /// if the ABR says it would arrive too late. Ok(None): interrupted by a
    /// command.
    fn download_video(&mut self, seq: usize, level: usize, duration: f64, abandon: bool) -> Result<Option<Got>, FetchError> {
        let seg = self.video_lists[level].as_ref().unwrap().segments.get(seq).cloned().ok_or_else(|| FetchError::Network(format!("no segment {} in variant {}", seq, level)))?;
        let next = self.next_durations(seq);
        let mut tries = 0;
        loop {
            let mut lower = None;
            let mut last_check = Instant::now();
            let start = Instant::now();
            let sh = self.sh.clone();
            let levels = self.levels.clone();
            let (last, max_level, audio_bps, buffer_max) = (self.last_level, self.max_level(), self.audio_bps(), self.cfg.max_buffer_secs);
            let abr = &mut self.abr;
            let r = self.fetcher.get(&seg.uri, seg.range.as_ref(), |p: &Progress| {
                if sh.cancel.load(Ordering::SeqCst) {
                    return false;
                }
                let rate = p.bytes as f64 * 8.0 / p.transfer.as_secs_f64().max(0.01);
                let left = p.total.map(|t| (t.saturating_sub(p.bytes)) as f64 * 8.0 / rate).unwrap_or(0.0);
                if sh.soon.load(Ordering::SeqCst) && left > 1.0 {
                    return false;
                }
                if abandon && last_check.elapsed() >= Duration::from_millis(100) {
                    last_check = Instant::now();
                    let (buffer, starting) = {
                        let i = sh.lock();
                        (secs((i.video_end() - i.pos()).max(0)), i.position.is_none())
                    };
                    let ctx = Ctx { levels: &levels, next: &next, buffer, buffer_max, last, max_level, audio_bps, starting };
                    let f = InFlight {
                        level,
                        bytes: p.bytes,
                        total: p.total,
                        ttfb: p.ttfb.as_secs_f64(),
                        transfer: p.transfer.as_secs_f64(),
                        elapsed: start.elapsed().as_secs_f64(),
                        duration,
                    };
                    if let Some(l) = abr.abandon(&ctx, &f).filter(|l| *l < level) {
                        lower = Some(l);
                        return false;
                    }
                }
                true
            });
            return match r {
                Ok(f) => Ok(Some(Got::Data(f))),
                Err(FetchError::Cancelled) => Ok(lower.map(Got::Lower)),
                Err(FetchError::Network(e)) if tries < 3 => {
                    tries += 1;
                    eprintln!("player: {} (retry {})", e, tries);
                    std::thread::sleep(Duration::from_secs(1 << tries));
                    continue;
                }
                Err(e) => Err(e),
            };
        }
    }

    /// Audio frames as the sink gets them: stereo AAC as 5.1 if asked.
    fn lay_out(&self, mut units: Vec<Unit>) -> Vec<Unit> {
        if self.opts.stereo_as_51 {
            for u in units.iter_mut().filter(|u| u.codec == Codec::Aac) {
                if let Some(d) = aac::stereo_as_51(&u.data) {
                    u.data = d;
                }
            }
        }
        units
    }

    fn demux_video(&self, level: usize, data: &[u8], near: f64) -> Result<(Vec<Unit>, Vec<Unit>), FetchError> {
        let bad = |e: String| FetchError::Network(format!("demux: {}", e));
        match &self.inits[level] {
            Some(init) => Ok((mp4::video_units(init, data).map_err(bad)?, Vec::new())),
            None => {
                let v = ts::video_units(data, from_secs(near)).map_err(bad)?;
                let a = if self.muxed_audio { ts::audio_units(data, from_secs(near)).unwrap_or_default() } else { Vec::new() };
                Ok((v, self.lay_out(a)))
            }
        }
    }

    fn fetch_video(&mut self, buffer: f64, starting: bool) -> Result<(), FetchError> {
        let seq = self.next_video;
        let next = self.next_durations(seq);
        let duration = next.first().copied().unwrap_or(10.0);
        let mut level = match self.fixed_level() {
            Some(l) => l,
            None => self.decide(&next, buffer, starting, |abr, ctx| abr.choose(ctx)).min(self.max_level()),
        };
        loop {
            self.ensure_video_list(level)?;
            self.ensure_init(level)?;
            let abandon = self.fixed_level().is_none();
            match self.download_video(seq, level, duration, abandon)? {
                None => return Ok(()), // a command came in
                Some(Got::Lower(l)) => {
                    eprintln!("player: segment {} abandoned at level {} for {}", seq, level, l);
                    level = l;
                }
                Some(Got::Data(f)) => {
                    let near = self.timeline().segments[seq].start;
                    self.abr.on_download(&Download {
                        bytes: f.data.len() as u64,
                        ttfb: f.ttfb.as_secs_f64(),
                        transfer: f.transfer.as_secs_f64(),
                        level: Some(level),
                        advertised: self.levels[level].bandwidth,
                        duration,
                    });
                    let (video, audio) = self.demux_video(level, &f.data, near)?;
                    if std::env::var_os("PLAYER_LOG").is_some() {
                        eprintln!(
                            "player: segment {} at {:.1} s: level {} ({}p), {:.2} MB in {:.2} s, buffer {:.1} s",
                            seq,
                            near,
                            level,
                            self.levels[level].height,
                            f.data.len() as f64 / 1e6,
                            (f.ttfb + f.transfer).as_secs_f64(),
                            buffer
                        );
                    }
                    self.next_video = seq + 1;
                    self.last_level = Some(level);
                    let n = self.timeline().segments.len();
                    if !audio.is_empty() {
                        self.push(false, Seg::new(seq, None, audio), usize::MAX);
                    }
                    self.push(true, Seg::new(seq, Some(level), video), n);
                    if self.muxed_audio && self.next_video >= n {
                        let mut i = self.sh.lock();
                        i.audio_done = true;
                    }
                    self.sh.status().bandwidth = self.abr.bandwidth();
                    return Ok(());
                }
            }
        }
    }

    fn fetch_audio_segment(&mut self, track: usize, seq: usize) -> Result<Option<Vec<Unit>>, FetchError> {
        let list = &self.audio_lists[&track];
        let seg = list.segments[seq].clone();
        let f = match self.fetch_plain(&seg.uri, seg.range.as_ref()) {
            Ok(f) => f,
            Err(FetchError::Cancelled) => return Ok(None),
            Err(e) => return Err(e),
        };
        self.abr.on_download(&Download { bytes: f.data.len() as u64, ttfb: f.ttfb.as_secs_f64(), transfer: f.transfer.as_secs_f64(), level: None, advertised: 0.0, duration: seg.duration });
        self.audio_bits += f.data.len() as f64 * 8.0;
        self.audio_secs += seg.duration;
        let units = ts::audio_units(&f.data, from_secs(seg.start)).map_err(|e| FetchError::Network(format!("demux: {}", e)))?;
        let units = self.lay_out(units);
        if let Some(u) = units.first() {
            let mut s = self.sh.status();
            if let Some(t) = s.audio_tracks.get_mut(track) {
                t.codec = Some(u.codec);
            }
        }
        Ok(Some(units))
    }

    fn fetch_audio(&mut self) -> Result<(), FetchError> {
        let seq = self.next_audio;
        let Some(mut units) = self.fetch_audio_segment(self.audio, seq)? else { return Ok(()) };
        // kino.watch's playlist times are rounded: a segment's frames can
        // start up to ~0.1 s after its playlist time. Where that leaves a
        // hole at the position, take the previous segment's last frames.
        if let Some(from) = self.audio_from.take().map(from_secs) {
            if seq > 0 && units.first().map(|u| u.pts > from).unwrap_or(false) {
                let Some(prev) = self.fetch_audio_segment(self.audio, seq - 1)? else {
                    self.audio_from = Some(secs(from));
                    return Ok(());
                };
                let start = units[0].pts;
                let mut head: Vec<Unit> = prev.into_iter().filter(|u| u.end() > from && u.pts < start).collect();
                head.append(&mut units);
                units = head;
            }
        }
        self.next_audio = seq + 1;
        let n = self.audio_list().map(|m| m.segments.len()).unwrap_or(0);
        self.push(false, Seg::new(seq, None, units), n);
        Ok(())
    }

    /// Change the dub without a gap: fetch the new track's segment for the
    /// audio already handed to the sink, and continue from the frame after
    /// it; queued audio of the old track is dropped.
    fn switch_audio(&mut self, track: usize) -> Result<(), FetchError> {
        if track == self.audio || track >= self.tracks.len() {
            return Ok(());
        }
        if let Err(e) = self.ensure_audio_list(track) {
            eprintln!("player: audio track {}: {}", track, e);
            return Ok(());
        }
        let join = {
            let i = self.sh.lock();
            i.fed_audio_end.unwrap_or(i.anchor)
        };
        let n = self.audio_lists[&track].segments.len();
        // Near a segment start, the previous segment may hold the joining
        // frame (playlist times are rounded; see fetch_audio).
        let mut seq = self.audio_lists[&track].segment_at((secs(join) - 0.5).max(0.0));
        loop {
            let Some(units) = self.fetch_audio_segment(track, seq)? else { return Ok(()) };
            let mut i = self.sh.lock();
            if i.gen != self.gen {
                return Ok(());
            }
            let j = i.fed_audio_end.unwrap_or(i.anchor);
            let keep: Vec<Unit> = units.into_iter().filter(|u| u.pts + u.duration / 2 > j).collect();
            if keep.is_empty() && seq + 1 < n {
                // The sink got past this segment while it downloaded.
                drop(i);
                seq += 1;
                continue;
            }
            let old: usize = i.audio.iter().map(|s| s.bytes).sum();
            i.bytes -= old;
            i.audio.clear();
            let seg = Seg::new(seq, None, keep);
            i.bytes += seg.bytes;
            i.audio.push_back(seg);
            i.audio_done = seq + 1 >= n;
            drop(i);
            self.audio = track;
            self.next_audio = seq + 1;
            self.sh.status().audio = track;
            self.sh.cv.notify_all();
            return Ok(());
        }
    }

    /// With the buffer full, fetch a queued segment again at a higher level.
    fn try_replace(&mut self) -> Result<bool, FetchError> {
        if self.fixed_level().is_some() || self.levels.len() < 2 {
            return Ok(false);
        }
        let (queued, seqs, buffer) = {
            let i = self.sh.lock();
            let pos = i.pos();
            let lead = from_secs(self.cfg.video_lead + 1.0);
            let mut q = Vec::new();
            let mut seqs = Vec::new();
            for s in i.video.iter().filter(|s| !s.started && s.start - pos > lead) {
                q.push(Queued { level: s.variant.unwrap_or(0), ahead: secs(s.start - pos), duration: secs(s.end - s.start) });
                seqs.push(s.seq);
            }
            (q, seqs, secs((i.video_end() - pos).max(0)))
        };
        let next = self.next_durations(self.next_video);
        let pick = self.decide(&next, buffer, false, |abr, ctx| abr.replace(ctx, &queued));
        let Some((qi, level)) = pick else { return Ok(false) };
        let seq = seqs[qi];
        let duration = queued[qi].duration;
        self.ensure_video_list(level)?;
        self.ensure_init(level)?;
        let Some(Got::Data(f)) = self.download_video(seq, level, duration, false)? else { return Ok(true) };
        self.abr.on_download(&Download {
            bytes: f.data.len() as u64,
            ttfb: f.ttfb.as_secs_f64(),
            transfer: f.transfer.as_secs_f64(),
            level: Some(level),
            advertised: self.levels[level].bandwidth,
            duration,
        });
        let near = self.timeline().segments[seq].start;
        let (video, _) = self.demux_video(level, &f.data, near)?;
        let mut i = self.sh.lock();
        if i.gen == self.gen {
            if let Some(s) = i.video.iter_mut().find(|s| s.seq == seq && !s.started) {
                let new = Seg::new(seq, Some(level), video);
                let delta = new.bytes as isize - s.bytes as isize;
                *s = new;
                i.bytes = (i.bytes as isize + delta) as usize;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::SECOND;
    use crate::sink::{MockReport, MockSink};
    use crate::testing::{server, Server, TAGS};

    fn start(srv: &Server, opts: Options, speed: f64) -> (Player, MockSink) {
        let sink = MockSink::new(speed);
        let cfg = Config { video_lead: 1.0, audio_lead: 0.5, start_lead: 2.0, ..Config::default() };
        (Player::start(&srv.url("/master.m3u8"), opts, cfg, Box::new(sink.clone())), sink)
    }

    fn wait(p: &Player, what: &str, secs: f64, f: impl Fn(&Status) -> bool) -> Status {
        let t = Instant::now();
        loop {
            let s = p.status();
            if f(&s) {
                return s;
            }
            assert!(t.elapsed().as_secs_f64() < secs, "timed out waiting for {}: {:?}", what, s);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn clean(r: &MockReport) {
        assert!(r.problems.is_empty(), "{:?}", r.problems);
    }

    #[test]
    fn plays_to_the_end() {
        let srv = server();
        let (p, sink) = start(&srv, Options::default(), 8.0);
        let s = wait(&p, "the end", 20.0, |s| s.state == State::Ended);
        assert_eq!(s.variants.iter().map(|v| v.height).collect::<Vec<_>>(), vec![360, 720]);
        assert!(s.variants.iter().all(|v| v.hdr));
        assert_eq!(s.audio_tracks.len(), 3);
        assert_eq!(s.audio, 0);
        assert_eq!(s.subtitles.len(), 1);
        assert!((s.duration - 12.0).abs() < 1e-9);
        assert_eq!(s.audio_tracks[0].codec, Some(Codec::Aac));
        p.stop();
        let r = sink.report();
        clean(&r);
        assert!(r.eos);
        assert_eq!(r.video_units, 60);
        assert_eq!(r.first_video, vec![(0, true)]);
        assert!(r.audio_gaps.is_empty(), "{:?}", r.audio_gaps);
        let info = r.opened.unwrap();
        assert_eq!((info.video, info.width, info.height, info.hdr), (Codec::H265, 1280, 720, true));
        assert_eq!(info.audio, Some(AudioInfo { codec: Codec::Aac, rate: 48000, channels: 6 }));
        assert!(r.audio_tags.iter().all(|t| t.1 == TAGS[0]));
    }

    #[test]
    fn starts_at_a_position_from_its_keyframe() {
        let srv = server();
        let (p, sink) = start(&srv, Options { start: 5.0, ..Options::default() }, 8.0);
        wait(&p, "playing", 10.0, |s| s.state == State::Playing || s.state == State::Ended);
        p.stop();
        let r = sink.report();
        clean(&r);
        assert_eq!(r.first_video, vec![(4 * SECOND, true)]);
        assert_eq!(r.opened.unwrap().start, 5 * SECOND);
        // Nothing before the segment holding the start was fetched.
        assert!(!srv.control.lock().unwrap().requests.iter().any(|r| r.ends_with("/s0.m4s") || r.ends_with("/s1.m4s")));
    }

    #[test]
    fn seeks() {
        let srv = server();
        let (p, sink) = start(&srv, Options::default(), 2.0);
        wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 0.5);
        p.command(Command::Seek(8.5));
        let s = wait(&p, "the seek", 10.0, |s| s.state == State::Playing && s.position > 8.5);
        assert!(s.position < 11.0, "{}", s.position);
        p.stop();
        let r = sink.report();
        clean(&r);
        assert_eq!(r.seeks, 1);
        assert_eq!(r.first_video.len(), 2);
        assert_eq!(r.first_video[1], (8 * SECOND, true));
    }

    #[test]
    fn audio_covers_a_start_or_seek_on_a_segment_boundary() {
        // Audio segment 3 is at 6.000 s in the playlist; its frames start
        // at 6.016 s: audio has to come from segment 2 too.
        let srv = server();
        let (p, sink) = start(&srv, Options { start: 6.0, ..Options::default() }, 2.0);
        wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 6.5);
        p.command(Command::Seek(8.0));
        wait(&p, "the seek", 10.0, |s| s.state == State::Playing && s.position > 8.5);
        p.stop();
        let r = sink.report();
        clean(&r);
        assert_eq!(r.first_audio.len(), 2, "{:?}", r.first_audio);
        for (target, pts) in [(6 * SECOND, r.first_audio[0].1), (8 * SECOND, r.first_audio[1].1)] {
            assert!(pts <= target && target - pts < 30_000_000, "audio from {:.4} for {:.4}", secs(pts), secs(target));
        }
        assert!(r.audio_gaps.is_empty(), "{:?}", r.audio_gaps);
    }

    #[test]
    fn switches_dub_at_a_frame_boundary() {
        let srv = server();
        let (p, sink) = start(&srv, Options::default(), 2.0);
        wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 1.0);
        p.command(Command::SetAudio(1));
        wait(&p, "the switch", 10.0, |s| s.audio == 1);
        wait(&p, "the end", 20.0, |s| s.state == State::Ended);
        p.stop();
        let r = sink.report();
        clean(&r);
        // Old track, then the new one, never back; no gap or overlap.
        let first_new = r.audio_tags.iter().position(|t| t.1 == TAGS[1]).expect("new track fed");
        assert!(first_new > 0);
        assert!(r.audio_tags[..first_new].iter().all(|t| t.1 == TAGS[0]));
        assert!(r.audio_tags[first_new..].iter().all(|t| t.1 == TAGS[1]));
        assert!(r.audio_gaps.is_empty(), "{:?}", r.audio_gaps);
        // Heard soon: within the audio lead (0.5 s) + a segment download.
        let switched_at = r.audio_tags[first_new].0;
        assert!(switched_at < 4 * SECOND, "{}", switched_at);
    }

    #[test]
    fn stereo_dubs_reach_the_sink_as_51_if_asked() {
        for (opts, opened, fed) in [
            (Options::default(), 6, vec![6, 2]),
            (Options { stereo_as_51: true, ..Options::default() }, 6, vec![6]),
            (Options { audio: Some(1), ..Options::default() }, 2, vec![2, 6]),
            (Options { audio: Some(1), stereo_as_51: true, ..Options::default() }, 6, vec![6]),
        ] {
            let srv = server();
            let back = if opts.audio == Some(1) { 0 } else { 1 };
            let (p, sink) = start(&srv, opts.clone(), 4.0);
            wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 1.0);
            p.command(Command::SetAudio(back));
            wait(&p, "the end", 20.0, |s| s.state == State::Ended);
            p.stop();
            let r = sink.report();
            clean(&r);
            assert!(r.audio_gaps.is_empty(), "{:?}", r.audio_gaps);
            assert_eq!(r.opened.unwrap().audio.unwrap().channels, opened, "{:?}", opts);
            assert_eq!(r.aac_channels, fed, "{:?}", opts);
        }
    }

    #[test]
    fn dub_switch_refills_audio_with_a_full_buffer() {
        let srv = server();
        let sink = MockSink::new(2.0);
        // A cap the video alone exceeds: only audio may still be fetched.
        let cfg = Config { video_lead: 1.0, audio_lead: 0.5, start_lead: 2.0, max_buffer_bytes: 600, ..Config::default() };
        let p = Player::start(&srv.url("/master.m3u8"), Options::default(), cfg, Box::new(sink.clone()));
        wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 1.0);
        p.command(Command::SetAudio(1));
        wait(&p, "the end", 20.0, |s| s.state == State::Ended);
        p.stop();
        let r = sink.report();
        clean(&r);
        assert!(r.audio_gaps.is_empty(), "{:?}", r.audio_gaps);
        assert_eq!(r.stalls, 0);
    }

    #[test]
    fn switches_to_another_codec() {
        let srv = server();
        let (p, sink) = start(&srv, Options::default(), 2.0);
        wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 1.0);
        p.command(Command::SetAudio(2));
        wait(&p, "the end", 20.0, |s| s.state == State::Ended);
        let s = p.status();
        p.stop();
        let r = sink.report();
        clean(&r);
        assert_eq!(s.audio_tracks[2].codec, Some(Codec::Ac3));
        assert_eq!(r.audio_codec_changes.len(), 1);
        // Frames of different lengths: the join is within half a frame.
        for (_, gap) in &r.audio_gaps {
            assert!(gap.abs() <= 16 * 1_000_000, "{:?}", r.audio_gaps);
        }
        assert!(r.audio_gaps.len() <= 1);
    }

    #[test]
    fn fixed_and_changed_quality() {
        let srv = server();
        let (p, sink) = start(&srv, Options { quality: Quality::Fixed(360), ..Options::default() }, 1.0);
        wait(&p, "playing", 10.0, |s| s.state == State::Playing && s.position > 0.2);
        assert_eq!(p.status().variant, Some(0));
        p.command(Command::SetQuality(Quality::Fixed(720)));
        wait(&p, "720p on screen", 10.0, |s| s.variant == Some(1));
        p.stop();
        clean(&sink.report());
        let req = srv.control.lock().unwrap().requests.clone();
        // 360p is v1 in the master, 720p is v0.
        assert!(req.iter().any(|r| r.starts_with("/v1/s")));
        assert!(req.iter().any(|r| r.starts_with("/v0/s")));
    }

    #[test]
    fn reports_expired_links() {
        let srv = server();
        srv.control.lock().unwrap().forbidden.insert("/v1/s2.m4s".into());
        let (p, _sink) = start(&srv, Options { quality: Quality::Fixed(360), ..Options::default() }, 8.0);
        let s = wait(&p, "the error", 10.0, |s| s.state == State::Error);
        assert!(s.expired, "{:?}", s.error);
        p.stop();
    }
}
