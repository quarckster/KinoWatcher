// Probe LG's NDL DirectMedia (webOS 4) from Rust.
//
//   ndl-probe play:<dir>[:<src>[:<delay>]]   feed fMP4 video + TS audio segments (play.rs)
//   ndl-probe open    initialise NDL and try opening the video decoder with
//                     each source type and size, and the AAC audio decoder
//                     (no frames are fed)
//
// NDL registers on the Luna bus, which only works for a process the app
// manager launched as an app: so this ships as the native app
// com.kinowatcher.ndlprobe (native/ndl-probe/webos/). Launched that way it
// gets its launch parameters (JSON) as argv[1] and writes to LOG.

mod compat;
mod mp4;
mod ndl;
mod play;
mod ts;

use std::io::Write;

pub const APP_ID: &str = "com.kinowatcher.ndlprobe";
const LOG: &str = "/tmp/ndl-probe.log";

pub fn step(what: &str, r: ndl::Result) -> bool {
    match &r {
        Ok(()) => println!("  ok    {}", what),
        Err(e) => println!("  FAIL  {}: {}", what, e),
    }
    r.is_ok()
}

fn probe_open() {
    println!("NDL init as {}", APP_ID);
    if !step("NDL_DirectMediaInit", ndl::init(APP_ID)) {
        return;
    }
    step("NDL_DirectMediaSetAppState(FOREGROUND)", ndl::set_app_state(0));

    println!("video decoder:");
    // 1 = H264 is the only documented v1 source; 2.. might be HEVC/VP9.
    for &(w, h) in &[(1920, 1080), (3840, 2160)] {
        for source in 1..=4 {
            let info = ndl::VideoInfo { width: w, height: h, source };
            if step(&format!("open {}x{} source={}", w, h, source), ndl::video_open(info)) {
                step("  close", ndl::video_close());
            }
        }
    }

    step("NDL_DirectMediaQuit", ndl::quit());
}

/// One audio format per launch: a failed open can crash inside LG's
/// libkadaptor (delete_flow), which would hide the remaining results.
/// `which` is "<format>[:<no-delay mode>]", e.g. "pcm:1". With `with_video`
/// the video decoder is opened first (audio may need its playback flow).
fn probe_audio(which: &str, with_video: bool) {
    let mut parts = which.split(':');
    let fmt = parts.next().unwrap_or("");
    // moonlight-tv (webOS 4) uses mode 1 (custom) with thresholds 48 / 16.
    let no_delay: i32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let (name, source, ch) = match fmt {
        "pcm" => ("PCM 2ch", ndl::AUDIO_SRC_PCM, 2),
        "aac2" => ("AAC 2ch", ndl::AUDIO_SRC_AAC, 2),
        "aac6" => ("AAC 6ch", ndl::AUDIO_SRC_AAC, 6),
        "ac3" => ("AC3 6ch", ndl::AUDIO_SRC_AC3, 6),
        _ => return println!("unknown audio format {}", fmt),
    };
    println!("NDL init as {}", APP_ID);
    if !step("NDL_DirectMediaInit", ndl::init(APP_ID)) {
        return;
    }
    step("NDL_DirectMediaSetAppState(FOREGROUND)", ndl::set_app_state(0));
    let video = with_video && step("open video 1920x1080 H264", ndl::video_open(ndl::VideoInfo { width: 1920, height: 1080, source: ndl::VIDEO_SRC_H264 }));
    {
        let info = ndl::AudioInfo {
            number_of_channel: ch,
            bit_per_sample: 16,
            no_delay_mode: no_delay,
            no_delay_upper_time: if no_delay == 1 { 48 } else { 0 },
            no_delay_lower_time: if no_delay == 1 { 16 } else { 0 },
            channel: ndl::AUDIO_CH_MAIN,
            source,
            frequency: ndl::FREQ_48KHZ,
        };
        if step(&format!("open {} 48 kHz, no-delay mode {}", name, no_delay), ndl::audio_open(info)) {
            println!("  buffer remaining: {:?}", ndl::audio_buffer_remaining());
            step("  close", ndl::audio_close());
        }
    }
    if video {
        step("close video", ndl::video_close());
    }
    step("NDL_DirectMediaQuit", ndl::quit());
}

/// Send stdout and stderr (including LG's C++ abort messages) to LOG.
fn redirect_output() {
    extern "C" {
        fn dup2(old: i32, new: i32) -> i32;
    }
    use std::os::unix::io::AsRawFd;
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {
        unsafe {
            dup2(f.as_raw_fd(), 1);
            dup2(f.as_raw_fd(), 2);
        }
        std::mem::forget(f);
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    // From the app manager: argv[1] is the launch parameters as JSON.
    let mode = if arg.starts_with('{') {
        redirect_output();
        println!("---- launched with {}", arg);
        // {"mode":"open"} or {"mode":"audio:pcm"}
        arg.split("\"mode\":\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or("")
    } else {
        arg.as_str()
    };
    match mode {
        "open" => probe_open(),
        m if m.starts_with("audio:") => probe_audio(&m[6..], false),
        m if m.starts_with("av:") => probe_audio(&m[3..], true),
        // play:<dir>[:<video source type>[:<start delay s>]]
        m if m.starts_with("play:") => {
            let mut p = m[5..].split(':');
            let dir = p.next().unwrap_or("/tmp/kwseg");
            let source = p.next().and_then(|v| v.parse().ok()).unwrap_or(1);
            let delay = p.next().and_then(|v| v.parse().ok()).unwrap_or(15);
            play::play(dir, source, delay)
        }
        _ => {
            println!("usage: ndl-probe open   (or launch with {{\"mode\":\"open\"}})");
            println!("AT_HWCAP = {:#x}", compat::getauxval(16));
        }
    }
    let _ = std::io::stdout().flush();
}
