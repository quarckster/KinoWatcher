//! Test fixtures: a synthetic HLS title (two HEVC variants in fMP4, a 5.1
//! and a stereo AAC dub and one AC3 dub in TS) served by a tiny local HTTP
//! server.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::demux::{mp4, ts};

pub const SEGMENTS: usize = 6;
/// Audio tags: the first payload byte of every frame of each track.
/// (The stereo track's tag opens a channel pair element: 0x21.)
pub const TAGS: [u8; 3] = [0xa0, 0x21, 0xa2];

const AAC_FRAMES: usize = 94; // 94 × 1024 / 48 kHz = 2.0053 s
const AC3_FRAMES: usize = 63; // 63 × 1536 / 48 kHz = 2.016 s

#[derive(Default)]
pub struct Control {
    /// Paths answered with 403 (an expired link).
    pub forbidden: HashSet<String>,
    /// Paths requested, in order.
    pub requests: Vec<String>,
    /// Extra time to serve each response.
    pub delay: Duration,
}

pub struct Server {
    pub base: String,
    pub control: Arc<Mutex<Control>>,
}

impl Server {
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }
}

fn video_segment(k: usize) -> Vec<u8> {
    let samples: Vec<(u32, i32, bool, Vec<u8>)> = (0..10).map(|i| (18_000, 0, i == 0, vec![if i == 0 { 0x26 } else { 0x02 }, k as u8, i as u8])).collect();
    mp4::build::segment(k as u64 * 180_000, &samples)
}

fn audio_segment(track: usize, k: usize) -> Vec<u8> {
    let tag = TAGS[track];
    let (frames, samples, frame): (usize, i64, Vec<u8>) = if track == 2 {
        let mut f = ts::build::ac3(tag);
        f[6] = 0xeb;
        f[7] = 0xf8;
        (AC3_FRAMES, 1536, f)
    } else {
        let mut f = ts::build::adts(64, tag);
        f[7] = tag;
        if track == 1 {
            // Stereo: a channel pair element, then ID_END.
            f[3] = (f[3] & 0x3f) | (2 << 6);
            f[2] &= !1;
            f[63] = 0xe0;
        }
        (AAC_FRAMES, 1024, f)
    };
    // One PES per 4 frames, PTS continuous across segments.
    let first = (k * frames) as i64;
    let pes: Vec<(i64, Option<i64>, Vec<u8>)> = (0..frames)
        .step_by(4)
        .map(|i| {
            let n = 4.min(frames - i);
            let pts = (first + i as i64) * samples * 90_000 / 48_000;
            (pts, None, frame.repeat(n))
        })
        .collect();
    ts::build::ts(if track == 2 { 0xbd } else { 0xc0 }, &pes)
}

fn files() -> HashMap<String, Vec<u8>> {
    let mut f = HashMap::new();
    let mut master = String::from("#EXTM3U\n#EXT-X-VERSION:6\n");
    for (t, name) in ["RUS", "ENG", "RUS AC3"].iter().enumerate() {
        master += &format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"{}\",LANGUAGE=\"{}\",DEFAULT={},URI=\"a{}/index.m3u8\"\n",
            name,
            if t == 1 { "eng" } else { "rus" },
            if t == 0 { "YES" } else { "NO" },
            t
        );
    }
    master += "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"sub\",NAME=\"ENG\",LANGUAGE=\"eng\",URI=\"s0/index.m3u8\"\n";
    for (v, (w, h, bw)) in [(1280, 720, 2_000_000), (640, 360, 500_000)].iter().enumerate() {
        master += &format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={},RESOLUTION={}x{},CODECS=\"hvc1.2.4.L150.B0,mp4a.40.2\",VIDEO-RANGE=PQ,FRAME-RATE=5,AUDIO=\"aud\",SUBTITLES=\"sub\"\nv{}/index.m3u8\n",
            bw, w, h, v
        );
        let mut pl = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-VERSION:6\n#EXT-X-MEDIA-SEQUENCE:1\n#EXT-X-MAP:URI=\"init.mp4\"\n");
        for k in 0..SEGMENTS {
            pl += &format!("#EXTINF:2.000,\ns{}.m4s\n", k);
            f.insert(format!("/v{}/s{}.m4s", v, k), video_segment(k));
        }
        pl += "#EXT-X-ENDLIST\n";
        f.insert(format!("/v{}/index.m3u8", v), pl.into_bytes());
        f.insert(format!("/v{}/init.mp4", v), mp4::build::init_hevc(90_000, *w as u16, *h as u16, &[b"vps", b"sps", b"pps"]));
    }
    f.insert("/master.m3u8".into(), master.into_bytes());
    for t in 0..3 {
        // AAC: rounded like kino.watch's playlists (2.000 for 2.0053 s), so
        // a segment's audio starts a little after its playlist time.
        let d = if t == 2 { AC3_FRAMES as f64 * 0.032 } else { 2.0 };
        let mut pl = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-VERSION:3\n");
        for k in 0..SEGMENTS {
            pl += &format!("#EXTINF:{:.5},\ns{}.ts\n", d, k);
            f.insert(format!("/a{}/s{}.ts", t, k), audio_segment(t, k));
        }
        pl += "#EXT-X-ENDLIST\n";
        f.insert(format!("/a{}/index.m3u8", t), pl.into_bytes());
    }
    f
}

fn serve(mut stream: TcpStream, files: Arc<HashMap<String, Vec<u8>>>, control: Arc<Mutex<Control>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let path = line.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                break;
            }
        }
        let (forbidden, delay) = {
            let mut c = control.lock().unwrap();
            c.requests.push(path.clone());
            (c.forbidden.contains(&path), c.delay)
        };
        std::thread::sleep(delay);
        let (status, body): (&str, &[u8]) = match files.get(&path) {
            _ if forbidden => ("403 Forbidden", b""),
            Some(b) => ("200 OK", b),
            None => ("404 Not Found", b""),
        };
        let head = format!("HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n", status, body.len());
        if stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body)).is_err() {
            return;
        }
    }
}

pub fn server() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files());
    let control = Arc::new(Mutex::new(Control::default()));
    let c = control.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let (f, c) = (files.clone(), c.clone());
            std::thread::spawn(move || serve(s, f, c));
        }
    });
    Server { base, control }
}
