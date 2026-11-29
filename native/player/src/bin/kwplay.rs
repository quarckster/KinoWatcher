//! Play an HLS master URL with the player engine and the mock decoder,
//! printing the status every second (on the PC or on the TV).
//!
//!   kwplay <master URL> [--audio N] [--start S] [--quality auto|max:H|H] [--stereo-as-51]
//!          [--hlsjs] [--speed X] [--for S] [--at T:seek=S|audio=N|quality=Q|pause|play]...
//!          [--sink mock|smp] [--app-id ID] [-v]
//!
//! `--sink smp` (on the TV) plays through LG's pipeline for `--app-id`
//! (default com.kinowatcher.app, which must be in the foreground); run the
//! installed binary as root with APPID=com.kinowatcher.kwplay.

#[cfg(target_arch = "arm")]
#[path = "../../../ndl-probe/src/compat.rs"]
mod compat;

use std::time::{Duration, Instant};

use player::engine::{AbrKind, Command, Config, Options, Player, Quality, State};
use player::media::secs;
use player::sink::MockSink;

fn quality(s: &str) -> Quality {
    if s == "auto" {
        Quality::Auto
    } else if let Some(h) = s.strip_prefix("max:") {
        Quality::Max(h.parse().expect("max:<height>"))
    } else {
        Quality::Fixed(s.parse().expect("auto, max:<height> or <height>"))
    }
}

fn command(s: &str) -> Command {
    match s.split_once('=') {
        Some(("seek", v)) => Command::Seek(v.parse().expect("seek=<s>")),
        Some(("audio", v)) => Command::SetAudio(v.parse().expect("audio=<n>")),
        Some(("quality", v)) => Command::SetQuality(quality(v)),
        None if s == "pause" => Command::Pause,
        None if s == "play" => Command::Play,
        _ => panic!("unknown command {}", s),
    }
}

fn main() {
    #[cfg(target_arch = "arm")]
    let _ = compat::getauxval(16);
    #[cfg(target_arch = "arm")]
    if std::env::args().nth(1).as_deref() == Some("--abi-check") {
        println!("{:?}", player::smp::abi_check());
        return;
    }
    let mut args = std::env::args().skip(1);
    let url = args.next().unwrap_or_else(|| {
        eprintln!("usage: kwplay <master URL> [--audio N] [--start S] [--quality auto|max:H|H] [--stereo-as-51] [--hlsjs] [--speed X] [--for S] [--at T:CMD]...");
        std::process::exit(2);
    });
    let mut opts = Options::default();
    let mut cfg = Config::default();
    let mut speed = 1.0;
    let mut run_for = f64::INFINITY;
    let mut at: Vec<(f64, Command)> = Vec::new();
    let mut sink_kind = String::from("mock");
    let mut app_id = String::from("com.kinowatcher.app");
    let mut verbose = false;
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("value");
        match a.as_str() {
            "--audio" => opts.audio = Some(v().parse().unwrap()),
            "--start" => opts.start = v().parse().unwrap(),
            "--quality" => opts.quality = quality(&v()),
            "--bandwidth" => opts.bandwidth_hint = Some(v().parse::<f64>().unwrap() * 1e6),
            "--stereo-as-51" => opts.stereo_as_51 = true,
            "--hlsjs" => cfg.abr = AbrKind::HlsJs,
            "--speed" => speed = v().parse().unwrap(),
            "--for" => run_for = v().parse().unwrap(),
            "--sink" => sink_kind = v(),
            "--app-id" => app_id = v(),
            "-v" => verbose = true,
            "--video-lead" => cfg.video_lead = v().parse().unwrap(),
            "--audio-lead" => cfg.audio_lead = v().parse().unwrap(),
            "--at" => {
                let s = v();
                let (t, c) = s.split_once(':').expect("T:CMD");
                at.push((t.parse().unwrap(), command(c)));
            }
            _ => panic!("unknown option {}", a),
        }
    }
    at.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let sink = MockSink::new(speed);
    #[cfg(target_arch = "arm")]
    let mut smp_stats = None;
    let player = match sink_kind.as_str() {
        "mock" => Player::start(&url, opts, cfg, Box::new(sink.clone())),
        #[cfg(target_arch = "arm")]
        "smp" => {
            let s = player::smp::SmpSink::new(&app_id, verbose);
            smp_stats = Some(s.stats());
            Player::start(&url, opts, cfg, Box::new(s))
        }
        other => panic!("unknown sink {} (mock{})", other, if cfg!(target_arch = "arm") { ", smp" } else { "" }),
    };
    let _ = (&app_id, verbose);
    #[allow(unused_mut)]
    let mut sink_line = || -> String {
        #[cfg(target_arch = "arm")]
        if let Some(st) = &smp_stats {
            use std::sync::atomic::Ordering::Relaxed;
            return format!(
                "smp fed {} v (skipped {}) / {} a (dropped {}, skipped {}, replay {}), full {}, frames {} at {:.3}, playtime {}",
                st.video.load(Relaxed),
                st.skipped_video.load(Relaxed),
                st.audio.load(Relaxed),
                st.dropped_audio.load(Relaxed),
                st.skipped_audio.load(Relaxed),
                st.replay_queued.load(Relaxed),
                st.full.load(Relaxed),
                st.frames.load(Relaxed),
                st.frame_pts.load(Relaxed) as f64 / 1e9,
                st.playtime.load(Relaxed)
            );
        }
        let r = sink.report();
        format!("fed {} v / {} a, {:.1} MB", r.video_units, r.audio_units, r.bytes as f64 / 1e6)
    };
    let start = Instant::now();
    let mut next_print = 0.0;
    let mut first = true;
    loop {
        let t = start.elapsed().as_secs_f64();
        while at.first().map(|a| a.0 <= t).unwrap_or(false) {
            let (_, c) = at.remove(0);
            println!("{:6.1}s >> {:?}", t, c);
            player.command(c);
        }
        let s = player.status();
        if first && s.duration > 0.0 {
            first = false;
            println!(
                "variants: {}",
                s.variants.iter().map(|v| format!("{}p {:.2} Mbps{}", v.height, v.bandwidth as f64 / 1e6, if v.hdr { " HDR" } else { "" })).collect::<Vec<_>>().join(", ")
            );
            println!("audio: {} tracks, playing #{} {}; subtitles: {}; duration {:.0} s", s.audio_tracks.len(), s.audio, s.audio_tracks.get(s.audio).map(|a| a.name.as_str()).unwrap_or("-"), s.subtitles.len(), s.duration);
        }
        if t >= next_print {
            next_print += 1.0;
            println!(
                "{:6.1}s {:<9} pos {:7.1} buf {:6.1}s {:>5} bw {:6.1} Mbps audio #{} {:?} | {}",
                t,
                format!("{:?}", s.state),
                s.position,
                s.buffered,
                s.variant.and_then(|v| s.variants.get(v)).map(|v| format!("{}p", v.height)).unwrap_or("-".into()),
                s.bandwidth / 1e6,
                s.audio,
                s.audio_tracks.get(s.audio).and_then(|a| a.codec),
                sink_line()
            );
        }
        if matches!(s.state, State::Ended | State::Error) || t >= run_for {
            if let Some(e) = &s.error {
                println!("error: {}{}", e, if s.expired { " (link expired)" } else { "" });
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let s = player.status();
    player.stop();
    let r = sink.report();
    println!(
        "report: opened {:?}\n  video units {}, audio units {}, {:.1} MB, seeks {}, stalls (sink) {}, stalls (player) {}, eos {}",
        r.opened, r.video_units, r.audio_units, r.bytes as f64 / 1e6, r.seeks, r.stalls, s.stalls, r.eos
    );
    println!("  first video units: {:?}", r.first_video.iter().map(|(t, k)| format!("{:.3}{}", secs(*t), if *k { " key" } else { " NOT KEY" })).collect::<Vec<_>>());
    println!("  audio gaps/overlaps: {:?}", r.audio_gaps.iter().map(|(t, g)| format!("{:.3}: {:+.1} ms", secs(*t), *g as f64 / 1e6)).collect::<Vec<_>>());
    println!("  audio codec changes: {:?}", r.audio_codec_changes.iter().map(|(t, a, b)| format!("{:.3}: {:?}->{:?}", secs(*t), a, b)).collect::<Vec<_>>());
    println!("  problems: {:?}", r.problems);
}
