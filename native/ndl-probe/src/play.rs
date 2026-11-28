// Step 3: feed real kino.watch HLS4 segments to NDL and count the frames it
// reports back. Input directory (copied to the TV beforehand):
//   init.mp4, v01.m4s, v02.m4s, …   fMP4 video (HEVC or H.264), or
//   v01.ts, v02.ts, …               MPEG-TS video (older encodes)
//   a01.ts, a02.ts, …               MPEG-TS audio (AAC/ADTS)

use crate::{mp4, ndl, step, ts, APP_ID};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static CALLBACKS: AtomicU64 = AtomicU64::new(0);
static LAST_FRAME: AtomicU64 = AtomicU64::new(0);

extern "C" fn on_frame(userdata: u64) {
    CALLBACKS.fetch_add(1, Ordering::Relaxed);
    LAST_FRAME.store(userdata, Ordering::Relaxed);
}

fn files(dir: &str, prefix: &str, ext: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(prefix) && n.ends_with(ext))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.into_iter().map(|n| format!("{}/{}", dir, n)).collect()
}

fn sleep_until(t: Instant) {
    let now = Instant::now();
    if t > now {
        std::thread::sleep(t - now);
    }
}

/// `source` is NDL's video source type (1 = H.264; others undocumented).
pub fn play(dir: &str, source: i32, delay_s: u64) {
    if !std::path::Path::new(&format!("{}/init.mp4", dir)).exists() {
        return play_ts_video(dir, source, delay_s);
    }
    let init = match std::fs::read(format!("{}/init.mp4", dir)).map_err(|e| e.to_string()).and_then(|b| mp4::parse_init(&b)) {
        Ok(i) => i,
        Err(e) => return println!("init.mp4: {}", e),
    };
    println!(
        "video {} {}x{} timescale {} nal_len {} param sets {}",
        String::from_utf8_lossy(&init.codec), init.width, init.height, init.timescale, init.nal_len, init.param_sets.len()
    );
    // Annex B access units with presentation offsets (decode order; no B-frame reordering needed for the decoder).
    let mut units: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut t: u64 = 0;
    for f in files(dir, "v", ".m4s") {
        let seg = std::fs::read(&f).map(|b| mp4::parse_segment(&b));
        match seg {
            Ok(Ok(samples)) => {
                for (i, s) in samples.iter().enumerate() {
                    // Segments start with a key frame: repeat the parameter sets there.
                    let prefix: &[Vec<u8>] = if i == 0 { &init.param_sets } else { &[] };
                    units.push((t, mp4::to_annex_b(&s.data, init.nal_len, prefix)));
                    t += s.duration as u64;
                }
            }
            Ok(Err(e)) => println!("{}: {}", f, e),
            Err(e) => println!("{}: {}", f, e),
        }
    }
    let ts = init.timescale as u64;
    let (w, h) = (init.width as i32, init.height as i32);
    run(dir, source, delay_s, w, h, units.into_iter().map(|(t, u)| (t * 1_000_000 / ts, u)).collect());
}

/// TS video: PES access units with 90 kHz PTS. The size comes from the
/// caller's file name convention-free guess (1920x1080); NDL reads the real
/// size from the SPS.
fn play_ts_video(dir: &str, source: i32, delay_s: u64) {
    let mut units: Vec<(u64, Vec<u8>)> = Vec::new();
    for f in files(dir, "v", ".ts") {
        if let Ok(b) = std::fs::read(&f) {
            units.extend(ts::video_units(&b));
        }
    }
    if units.is_empty() {
        return println!("no TS video units");
    }
    // Feed in decode order, paced by DTS≈ order of arrival; use PTS relative to the first.
    let base = units.iter().map(|u| u.0).min().unwrap();
    let mut t_us: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut prev = 0;
    for (pts, au) in units {
        // B-frames make PTS non-monotonic; pace by a running max so we never go back.
        let t = ((pts - base) * 1_000_000 / 90_000).max(prev);
        prev = t;
        t_us.push((t, au));
    }
    println!("TS video: {} access units, {:.1} s", t_us.len(), prev as f64 / 1e6);
    run(dir, source, delay_s, 1920, 1080, t_us);
}

/// Common part: `units` are (microseconds from start, Annex B access unit).
fn run(dir: &str, source: i32, delay_s: u64, w: i32, h: i32, units: Vec<(u64, Vec<u8>)>) {
    let mut audio: Vec<Vec<u8>> = Vec::new();
    for f in files(dir, "a", ".ts") {
        if let Ok(b) = std::fs::read(&f) {
            audio.extend(ts::adts_frames(&b));
        }
    }
    let (rate, channels) = audio.first().map(|f| ts::adts_info(f)).unwrap_or((48000, 2));
    // NDL is opened with at least 2 channels (mono AAC still decodes).
    let channels = channels.max(2);
    println!(
        "{} video frames ({:.1} s), {} AAC frames ({} Hz, {} ch)",
        units.len(), units.last().map(|u| u.0).unwrap_or(0) as f64 / 1e6, audio.len(), rate, channels
    );
    if units.is_empty() {
        return;
    }

    for s in (1..=delay_s).rev() {
        if s % 5 == 0 || s <= 3 {
            println!("starting in {} s", s);
        }
        std::thread::sleep(Duration::from_secs(1));
    }

    println!("NDL init as {}", APP_ID);
    if !step("NDL_DirectMediaInit", ndl::init(APP_ID)) {
        return;
    }
    step("SetAppState(FOREGROUND)", ndl::set_app_state(0));
    if !step(&format!("video open {}x{} source={}", w, h, source), ndl::video_open(ndl::VideoInfo { width: w, height: h, source })) {
        ndl::quit().ok();
        return;
    }
    // Letterbox into 1920x1080 like ss4s's FitVideo.
    let sh = 1920 * h / w;
    if sh <= 1080 {
        step("set area", ndl::video_set_area(0, (1080 - sh) / 2, 1920, sh));
    } else {
        let sw = 1920 * 1080 / sh;
        step("set area", ndl::video_set_area((1920 - sw) / 2, 0, sw, 1080));
    }
    step("set callback", ndl::video_set_callback(on_frame));
    let audio_ok = !audio.is_empty()
        && step(
            &format!("audio open AAC {} ch", channels),
            ndl::audio_open(ndl::AudioInfo {
                number_of_channel: channels,
                bit_per_sample: 16,
                no_delay_mode: 1,
                no_delay_upper_time: 48,
                no_delay_lower_time: 16,
                channel: ndl::AUDIO_CH_MAIN,
                source: ndl::AUDIO_SRC_AAC,
                frequency: if rate == 44100 { ndl::FREQ_44_1KHZ } else { ndl::FREQ_48KHZ },
            }),
        );

    let start = Instant::now() + Duration::from_millis(300);
    let audio_thread = if audio_ok {
        Some(std::thread::spawn(move || {
            let mut errors = 0;
            let mut first_err = String::new();
            for (i, f) in audio.iter().enumerate() {
                // Keep about 200 ms ahead of real time.
                let at = start + Duration::from_micros(i as u64 * 1024 * 1_000_000 / rate as u64);
                sleep_until(at.checked_sub(Duration::from_millis(200)).unwrap_or(at));
                if let Err(e) = ndl::audio_play(f) {
                    if errors == 0 {
                        first_err = e;
                    }
                    errors += 1;
                }
            }
            (audio.len(), errors, first_err)
        }))
    } else {
        None
    };

    let mut errors = 0;
    let mut first_err = String::new();
    let mut late = Duration::ZERO;
    let mut fed = 0;
    for (n, (pts, au)) in units.iter().enumerate() {
        let at = start + Duration::from_micros(*pts);
        sleep_until(at);
        let lag = Instant::now().saturating_duration_since(at);
        if lag > late {
            late = lag;
        }
        if let Err(e) = ndl::video_play_with_callback(au, n as u64) {
            if errors == 0 {
                first_err = e;
            }
            errors += 1;
        }
        fed += 1;
        if n % 120 == 0 {
            println!("  t={:.1}s fed {} frames, callbacks {}", start.elapsed().as_secs_f32(), fed, CALLBACKS.load(Ordering::Relaxed));
        }
    }
    std::thread::sleep(Duration::from_secs(2));
    println!(
        "video: fed {} frames, play errors {} {}, max lag {:?}, callbacks {} (last frame {})",
        fed, errors, first_err, late, CALLBACKS.load(Ordering::Relaxed), LAST_FRAME.load(Ordering::Relaxed)
    );
    if let Some(t) = audio_thread {
        let (n, e, first) = t.join().unwrap();
        println!("audio: fed {} frames, play errors {} {}", n, e, first);
        step("audio close", ndl::audio_close());
    }
    step("video close", ndl::video_close());
    step("NDL_DirectMediaQuit", ndl::quit());
}
