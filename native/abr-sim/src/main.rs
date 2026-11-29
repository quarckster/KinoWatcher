//! Trace-driven ABR simulator: plays a real kino.watch film's segment sizes
//! over network throughput traces with each ABR algorithm and compares
//! startup time, stalls, quality, switches and wasted downloads.
//!
//!   cargo run --release -p abr-sim --target x86_64-unknown-linux-gnu -- \
//!       [--film data/kino-film.csv] [--traces DIR] [--seeds N] [--only NAME]
//!       [--set switch=1,stall=4,...] [--log]
//!
//! Without --traces it uses generated traces (see `profiles`). A trace file
//! has one "seconds megabits-per-second" pair per line (Pensieve's format);
//! the trace loops if the film outlasts it.

use std::collections::VecDeque;

use player::abr::{Abr, Ctx, Download, HlsJs, InFlight, Level, Mpc, MpcParams, Queued};

// ------------------------------------------------------------------ film

struct Film {
    levels: Vec<Level>,
    /// [segment] duration.
    durations: Vec<f64>,
    /// [level][segment] bytes.
    sizes: Vec<Vec<u64>>,
    /// Audio segments: (start, duration, bytes).
    audio: Vec<(f64, f64, u64)>,
}

impl Film {
    fn load(path: &str) -> Film {
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {}", path, e));
        let mut levels = Vec::new();
        let mut sizes = Vec::new();
        let mut durations = Vec::new();
        let mut audio = Vec::new();
        for line in text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let mut cols = line.split(',');
            let name = cols.next().unwrap();
            let segs: Vec<(f64, u64)> = cols
                .map(|c| {
                    let (d, b) = c.split_once(':').unwrap();
                    (d.parse().unwrap(), b.parse().unwrap())
                })
                .collect();
            if let Some(rest) = name.strip_prefix('v') {
                let (h, bw) = rest.split_once(':').unwrap();
                levels.push(Level { bandwidth: bw.parse().unwrap(), height: h.parse().unwrap() });
                durations = segs.iter().map(|s| s.0).collect();
                sizes.push(segs.iter().map(|s| s.1).collect());
            } else if name == "aac" {
                let mut t = 0.0;
                for (d, b) in segs {
                    audio.push((t, d, b));
                    t += d;
                }
            }
        }
        Film { levels, durations, sizes, audio }
    }

    fn start(&self, i: usize) -> f64 {
        self.durations[..i].iter().sum()
    }

    /// Audio bytes covering media time [t0, t1).
    fn audio_bytes(&self, t0: f64, t1: f64) -> u64 {
        self.audio
            .iter()
            .map(|&(s, d, b)| {
                let overlap = (t1.min(s + d) - t0.max(s)).max(0.0);
                (b as f64 * overlap / d) as u64
            })
            .sum()
    }
}

// --------------------------------------------------------------- network

struct Net {
    name: String,
    /// (start time, bits per second), piecewise constant, looping.
    steps: Vec<(f64, f64)>,
    period: f64,
    rtt: f64,
}

impl Net {
    fn from_mbps(name: &str, per_second: &[f64], rtt: f64) -> Net {
        let steps = per_second.iter().enumerate().map(|(i, m)| (i as f64, m.max(0.0) * 1e6)).collect();
        Net { name: name.into(), steps, period: per_second.len() as f64, rtt }
    }

    fn load(path: &std::path::Path) -> Option<Net> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut steps = Vec::new();
        for l in text.lines() {
            let mut it = l.split_whitespace();
            let (Some(t), Some(m)) = (it.next(), it.next()) else { continue };
            steps.push((t.parse::<f64>().ok()?, m.parse::<f64>().ok()? * 1e6));
        }
        if steps.len() < 2 {
            return None;
        }
        let t0 = steps[0].0;
        for s in steps.iter_mut() {
            s.0 -= t0;
        }
        let period = steps.last().unwrap().0 + (steps[1].0 - steps[0].0);
        Some(Net { name: path.file_name()?.to_string_lossy().into(), steps, period, rtt: 0.08 })
    }

    /// Rate at time t and when it next changes.
    fn rate(&self, t: f64) -> (f64, f64) {
        let loops = (t / self.period).floor();
        let local = t - loops * self.period;
        let i = self.steps.partition_point(|s| s.0 <= local).max(1) - 1;
        let end = self.steps.get(i + 1).map(|s| s.0).unwrap_or(self.period);
        (self.steps[i].1, loops * self.period + end)
    }

    fn mean_mbps(&self, from: f64, to: f64) -> f64 {
        let mut t = from;
        let mut bits = 0.0;
        while t < to {
            let (r, until) = self.rate(t);
            let dt = until.min(to) - t;
            bits += r * dt.max(1e-6);
            t += dt.max(1e-6);
        }
        bits / (to - from) / 1e6
    }
}

/// Small deterministic RNG (xorshift64*), so runs repeat exactly.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let (u, v) = (self.next().max(1e-12), self.next());
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
}

/// Generated traces: one hour, one value per second.
fn profiles(seed: u64) -> Vec<Net> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ seed.wrapping_mul(0x1000_0000_01b3));
    let n = 3600;
    let mut out = Vec::new();
    let noisy = |rng: &mut Rng, mean: f64, sigma: f64| -> Vec<f64> { (0..n).map(|_| mean * (sigma * rng.normal() - sigma * sigma / 2.0).exp()).collect() };
    out.push(Net::from_mbps("fiber-50", &noisy(&mut rng, 50.0, 0.1), 0.03));
    out.push(Net::from_mbps("dsl-8", &noisy(&mut rng, 8.0, 0.2), 0.05));
    out.push(Net::from_mbps("busy-4", &noisy(&mut rng, 4.0, 0.5), 0.08));
    out.push(Net::from_mbps("slow-2", &noisy(&mut rng, 2.0, 0.3), 0.1));
    // Home Wi-Fi: 12 Mbps with dips to ~1.5 Mbps for 5–20 s every few minutes.
    let mut wifi = noisy(&mut rng, 12.0, 0.4);
    let mut t = 0;
    while t < n {
        t += 60 + (rng.next() * 180.0) as usize;
        let len = 5 + (rng.next() * 15.0) as usize;
        for v in wifi.iter_mut().skip(t).take(len) {
            *v = 1.5 * (0.3 * rng.normal()).exp();
        }
    }
    out.push(Net::from_mbps("wifi-dips", &wifi, 0.06));
    // A long drop: 20 Mbps, 3 minutes at 1.5 Mbps after 6 minutes.
    let drop: Vec<f64> = (0..n).map(|i| if (360..540).contains(&i) { 1.5 } else { 20.0 } * (0.15 * rng.normal()).exp()).collect();
    out.push(Net::from_mbps("long-drop", &drop, 0.05));
    // Outages: 10 Mbps with 3–8 s of nothing every 60–120 s.
    let mut flaky = noisy(&mut rng, 10.0, 0.3);
    let mut t = 0;
    while t < n {
        t += 60 + (rng.next() * 60.0) as usize;
        let len = 3 + (rng.next() * 5.0) as usize;
        for v in flaky.iter_mut().skip(t).take(len) {
            *v = 0.0;
        }
    }
    out.push(Net::from_mbps("outages", &flaky, 0.06));
    // Mobile hotspot: a random walk in log space between 0.5 and 20 Mbps.
    let mut x: f64 = 4.0f64.ln();
    let mut hot = Vec::with_capacity(n);
    for i in 0..n {
        if i % 5 == 0 {
            x = (x + 0.35 * rng.normal()).clamp(0.5f64.ln(), 20.0f64.ln());
        }
        hot.push(x.exp());
    }
    out.push(Net::from_mbps("hotspot", &hot, 0.12));
    out
}

// ------------------------------------------------------------ simulation

struct Buffered {
    index: usize,
    level: usize,
    duration: f64,
    video_bytes: u64,
    bytes: u64,
}

#[derive(Default, Clone)]
struct Stats {
    startup: f64,
    stall: f64,
    stalls: usize,
    /// (level, seconds) as played.
    played: Vec<(usize, f64)>,
    downloaded: f64,
    wasted: f64,
    abandons: usize,
    replaced: usize,
}

struct Sim<'a> {
    film: &'a Film,
    net: &'a Net,
    abr: Box<dyn Abr>,
    cap_secs: f64,
    cap_bytes: u64,
    t: f64,
    playing: bool,
    buffer: VecDeque<Buffered>,
    front_used: f64,
    in_stall: bool,
    next: usize,
    last: Option<usize>,
    audio_bits: f64,
    audio_secs: f64,
    s: Stats,
    log: bool,
}

const FEED_LEAD: f64 = 3.0;

impl<'a> Sim<'a> {
    fn buffered(&self) -> f64 {
        self.buffer.iter().map(|b| b.duration).sum::<f64>() - self.front_used
    }

    fn buffered_bytes(&self) -> u64 {
        self.buffer.iter().map(|b| b.bytes).sum()
    }

    fn advance(&mut self, dt: f64) {
        self.t += dt;
        if !self.playing {
            return;
        }
        let mut left = dt;
        while left > 1e-12 {
            let Some(front) = self.buffer.front() else {
                if self.next < self.film.durations.len() {
                    self.s.stall += left;
                    if !self.in_stall {
                        self.in_stall = true;
                        self.s.stalls += 1;
                    }
                }
                return;
            };
            self.in_stall = false;
            let c = (front.duration - self.front_used).min(left);
            self.front_used += c;
            left -= c;
            if self.front_used >= front.duration - 1e-9 {
                let b = self.buffer.pop_front().unwrap();
                self.s.played.push((b.level, b.duration));
                self.front_used = 0.0;
            }
        }
    }

    fn ctx<'b>(&self, next: &'b [f64]) -> Ctx<'b>
    where
        'a: 'b,
    {
        Ctx {
            levels: &self.film.levels,
            next,
            buffer: self.buffered(),
            buffer_max: self.cap_secs,
            last: self.last,
            max_level: self.film.levels.len() - 1,
            audio_bps: if self.audio_secs > 0.0 { self.audio_bits / self.audio_secs } else { 256_000.0 },
            starting: !self.playing,
        }
    }

    /// Download `bits` (one request); `abandon` may switch a video segment
    /// to a lower level. Returns (level, bytes, ttfb, transfer).
    fn download(&mut self, index: usize, mut level: Option<usize>, audio_bytes: u64, may_abandon: bool) -> (Option<usize>, u64, f64, f64) {
        loop {
            let bytes = match level {
                Some(l) => self.film.sizes[l][index],
                None => audio_bytes,
            };
            let bits = bytes as f64 * 8.0;
            let t_req = self.t;
            self.advance(self.net.rtt);
            let t_first = self.t;
            let mut done = 0.0;
            let mut abandoned = None;
            while done < bits {
                let (rate, until) = self.net.rate(self.t);
                let dt = (until - self.t).clamp(1e-3, 0.25);
                let step = if rate > 0.0 { dt.min((bits - done) / rate) } else { dt };
                done += rate * step;
                self.advance(step);
                if let (true, Some(l)) = (may_abandon, level) {
                    let end = (index + 6).min(self.film.durations.len());
                    let next = self.film.durations[index..end].to_vec();
                    let ctx = self.ctx(&next);
                    let f = InFlight {
                        level: l,
                        bytes: (done / 8.0) as u64,
                        total: Some(bytes),
                        ttfb: t_first - t_req,
                        transfer: self.t - t_first,
                        elapsed: self.t - t_req,
                        duration: self.film.durations[index],
                    };
                    if let Some(to) = self.abr.abandon(&ctx, &f) {
                        if to < l {
                            abandoned = Some(to);
                            break;
                        }
                    }
                }
            }
            self.s.downloaded += done / 8.0;
            if let Some(to) = abandoned {
                self.s.wasted += done / 8.0;
                self.s.abandons += 1;
                if self.log {
                    eprintln!("{:8.1}s abandon seg {} level {} -> {}", self.t, index, level.unwrap(), to);
                }
                level = Some(to);
                continue;
            }
            return (level, bytes, t_first - t_req, self.t - t_first);
        }
    }

    fn fetch_segment(&mut self, index: usize, level: usize, may_abandon: bool) -> (usize, u64, u64) {
        let (l, vbytes, ttfb, transfer) = self.download(index, Some(level), 0, may_abandon);
        let l = l.unwrap();
        let d = self.film.durations[index];
        self.abr.on_download(&Download { bytes: vbytes, ttfb, transfer, level: Some(l), advertised: self.film.levels[l].bandwidth, duration: d });
        let t0 = self.film.start(index);
        let abytes = self.film.audio_bytes(t0, t0 + d);
        let (_, abytes, ttfb, transfer) = self.download(index, None, abytes, false);
        self.abr.on_download(&Download { bytes: abytes, ttfb, transfer, level: None, advertised: 0.0, duration: d });
        self.audio_bits += abytes as f64 * 8.0;
        self.audio_secs += d;
        (l, vbytes, vbytes + abytes)
    }

    fn run(mut self) -> Stats {
        let n = self.film.durations.len();
        while self.next < n {
            let full = self.buffered() >= self.cap_secs || self.buffered_bytes() >= self.cap_bytes;
            if full {
                // Idle: maybe fetch a buffered segment again at a higher level.
                let end = (self.next + 5).min(n);
                let next = self.film.durations[self.next..end.max(self.next + 1).min(n)].to_vec();
                let mut ahead = -self.front_used;
                let queued: Vec<(usize, Queued)> = self
                    .buffer
                    .iter()
                    .enumerate()
                    .filter_map(|(i, b)| {
                        let q = Queued { level: b.level, ahead, duration: b.duration };
                        ahead += b.duration;
                        (i > 0 && q.ahead > FEED_LEAD).then_some((i, q))
                    })
                    .collect();
                let qs: Vec<Queued> = queued.iter().map(|q| q.1.clone()).collect();
                let ctx = self.ctx(&next);
                if let Some((qi, level)) = self.abr.replace(&ctx, &qs) {
                    let index = self.buffer[queued[qi].0].index;
                    let (l, vbytes, _) = self.fetch_segment_video_only(index, level);
                    if let Some(b) = self.buffer.iter_mut().skip(1).find(|b| b.index == index) {
                        self.s.wasted += b.video_bytes as f64;
                        b.bytes = b.bytes - b.video_bytes + vbytes;
                        b.video_bytes = vbytes;
                        b.level = l;
                        self.s.replaced += 1;
                        if self.log {
                            eprintln!("{:8.1}s replace seg {} -> level {}", self.t, index, l);
                        }
                    } else {
                        self.s.wasted += vbytes as f64;
                    }
                    continue;
                }
                let over = (self.buffered() - self.cap_secs).max(0.0);
                self.advance(over + 0.5);
                continue;
            }
            let end = (self.next + 5).min(n);
            let next = self.film.durations[self.next..end].to_vec();
            let ctx = self.ctx(&next);
            let level = self.abr.choose(&ctx).min(self.film.levels.len() - 1);
            let index = self.next;
            let (l, vbytes, bytes) = self.fetch_segment(index, level, true);
            if self.log {
                eprintln!("{:8.1}s seg {:3} level {} ({:.1} MB) buffer {:.1}s bw {:.1} Mbps", self.t, index, l, vbytes as f64 / 1e6, self.buffered(), self.abr.bandwidth() / 1e6);
            }
            self.buffer.push_back(Buffered { index, level: l, duration: self.film.durations[index], video_bytes: vbytes, bytes });
            self.last = Some(l);
            self.next += 1;
            if !self.playing {
                self.playing = true;
                self.s.startup = self.t;
            }
        }
        let rest = self.buffered();
        self.advance(rest + 1.0);
        self.s
    }

    fn fetch_segment_video_only(&mut self, index: usize, level: usize) -> (usize, u64, u64) {
        let (l, vbytes, ttfb, transfer) = self.download(index, Some(level), 0, false);
        let l = l.unwrap();
        self.abr.on_download(&Download { bytes: vbytes, ttfb, transfer, level: Some(l), advertised: self.film.levels[l].bandwidth, duration: self.film.durations[index] });
        (l, vbytes, vbytes)
    }
}

// --------------------------------------------------------------- reports

struct Algo {
    name: &'static str,
    cap_secs: f64,
    make: fn(&Net) -> Box<dyn Abr>,
}

static PARAMS: std::sync::OnceLock<MpcParams> = std::sync::OnceLock::new();

/// MpcParams with --set overrides (key=value,...).
fn params() -> MpcParams {
    PARAMS.get().cloned().unwrap_or_default()
}

fn parse_params(spec: &str) -> MpcParams {
    let mut p = MpcParams::default();
    for kv in spec.split(',').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').expect("key=value");
        let v: f64 = v.parse().expect("number");
        match k {
            "horizon" => p.horizon = v as usize,
            "stall" => p.stall = v,
            "startup" => p.startup = v,
            "switch" => p.switch = v,
            "reserve" => p.reserve = v,
            "reserve_cost" => p.reserve_cost = v,
            "replace_min_buffer" => p.replace_min_buffer = v,
            "hold_floor" => p.hold_floor = v,
            _ => panic!("unknown parameter {}", k),
        }
    }
    p
}

fn algos() -> Vec<Algo> {
    vec![
        Algo { name: "hls.js", cap_secs: 30.0, make: |_| Box::new(HlsJs::new()) },
        Algo { name: "mpc-30s", cap_secs: 30.0, make: |_| Box::new(Mpc::new(MpcParams { replace_min_buffer: f64::INFINITY, ..params() }, None)) },
        Algo { name: "mpc", cap_secs: 600.0, make: |_| Box::new(Mpc::new(params(), None)) },
        // A returning viewer: the last session's estimate (the link's first minute).
        Algo { name: "mpc+hint", cap_secs: 600.0, make: |n| Box::new(Mpc::new(params(), Some(n.mean_mbps(0.0, 60.0) * 1e6))) },
    ]
}

#[derive(Default, Clone)]
struct Summary {
    runs: usize,
    startup: f64,
    stall: f64,
    stalls: f64,
    mbps: f64,
    top: f64,
    switches: f64,
    wasted_mb: f64,
    qoe: f64,
}

fn summarize(film: &Film, s: &Stats) -> Summary {
    let total: f64 = s.played.iter().map(|p| p.1).sum();
    let mbps = s.played.iter().map(|p| film.levels[p.0].bandwidth / 1e6 * p.1).sum::<f64>() / total;
    let top_level = film.levels.len() - 1;
    let top = s.played.iter().filter(|p| p.0 == top_level).map(|p| p.1).sum::<f64>() / total;
    let switches = s.played.windows(2).filter(|w| w[0].0 != w[1].0).count();
    // Pensieve's linear QoE per segment: bitrate − 4.3 × stall − |Δbitrate|
    // (Mbps; startup counted as stall).
    let r: Vec<f64> = s.played.iter().map(|p| film.levels[p.0].bandwidth / 1e6).collect();
    let smooth: f64 = r.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
    let qoe = (r.iter().sum::<f64>() - 4.3 * (s.stall + s.startup) - smooth) / r.len() as f64;
    Summary { runs: 1, startup: s.startup, stall: s.stall, stalls: s.stalls as f64, mbps, top, switches: switches as f64, wasted_mb: s.wasted / 1e6, qoe }
}

fn add(a: &mut Summary, b: &Summary) {
    a.runs += b.runs;
    a.startup += b.startup;
    a.stall += b.stall;
    a.stalls += b.stalls;
    a.mbps += b.mbps;
    a.top += b.top;
    a.switches += b.switches;
    a.wasted_mb += b.wasted_mb;
    a.qoe += b.qoe;
}

fn print_row(name: &str, s: &Summary) {
    let n = s.runs as f64;
    println!(
        "  {:<9} {:>7.1} {:>7.1} {:>6.1} {:>8.2} {:>6.0}% {:>8.1} {:>8.0} {:>7.2}",
        name,
        s.startup / n,
        s.stall / n,
        s.stalls / n,
        s.mbps / n,
        100.0 * s.top / n,
        s.switches / n,
        s.wasted_mb / n,
        s.qoe / n
    );
}

fn header() {
    println!("  {:<9} {:>7} {:>7} {:>6} {:>8} {:>7} {:>8} {:>8} {:>7}", "algo", "start s", "stall s", "stalls", "avg Mbps", "4K", "switches", "waste MB", "QoE");
}

fn main() {
    let mut film_path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/kino-film.csv").to_string();
    let mut traces: Option<String> = None;
    let mut seeds = 5u64;
    let mut only: Option<String> = None;
    let mut log = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--film" => film_path = args.next().expect("--film FILE"),
            "--traces" => traces = args.next(),
            "--seeds" => seeds = args.next().and_then(|v| v.parse().ok()).expect("--seeds N"),
            "--only" => only = args.next(),
            "--log" => log = true,
            "--set" => {
                let _ = PARAMS.set(parse_params(&args.next().expect("--set key=value,...")));
            }
            _ => {
                eprintln!("usage: abr-sim [--film FILE] [--traces DIR] [--seeds N] [--only TRACE] [--set key=value,...] [--log]");
                std::process::exit(2);
            }
        }
    }
    let film = Film::load(&film_path);
    let minutes = film.durations.iter().sum::<f64>() / 60.0;
    println!(
        "film: {} segments ({:.0} min), levels {}",
        film.durations.len(),
        minutes,
        film.levels.iter().map(|l| format!("{}p {:.2} Mbps", l.height, l.bandwidth / 1e6)).collect::<Vec<_>>().join(", ")
    );

    // Groups of traces: generated profiles over several seeds, or files.
    let mut groups: Vec<(String, Vec<Net>)> = Vec::new();
    if let Some(dir) = traces {
        let mut files: Vec<_> = std::fs::read_dir(&dir).expect("trace dir").filter_map(|e| e.ok()).map(|e| e.path()).collect();
        files.sort();
        let nets: Vec<Net> = files.iter().filter_map(|p| Net::load(p)).collect();
        groups.push((dir, nets));
    } else {
        let per_seed: Vec<Vec<Net>> = (0..seeds).map(profiles).collect();
        for i in 0..per_seed[0].len() {
            let name = per_seed[0][i].name.clone();
            let mut nets = Vec::new();
            for s in per_seed.iter() {
                nets.push(Net { name: s[i].name.clone(), steps: s[i].steps.clone(), period: s[i].period, rtt: s[i].rtt });
            }
            groups.push((name, nets));
        }
    }

    let algos = algos();
    let mut overall: Vec<Summary> = vec![Summary::default(); algos.len()];
    for (name, nets) in groups.iter() {
        if only.as_deref().map(|o| o != name).unwrap_or(false) {
            continue;
        }
        let mean = nets.iter().map(|n| n.mean_mbps(0.0, minutes * 60.0)).sum::<f64>() / nets.len() as f64;
        println!("\n{} ({} run{}, mean {:.1} Mbps)", name, nets.len(), if nets.len() == 1 { "" } else { "s" }, mean);
        header();
        for (ai, a) in algos.iter().enumerate() {
            let mut sum = Summary::default();
            for net in nets {
                if log {
                    eprintln!("--- {} on {}", a.name, net.name);
                }
                let sim = Sim {
                    film: &film,
                    net,
                    abr: (a.make)(net),
                    cap_secs: a.cap_secs,
                    cap_bytes: std::env::var("SIM_CAP_MB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(96) << 20,
                    t: 0.0,
                    playing: false,
                    buffer: VecDeque::new(),
                    front_used: 0.0,
                    in_stall: false,
                    next: 0,
                    last: None,
                    audio_bits: 0.0,
                    audio_secs: 0.0,
                    s: Stats::default(),
                    log,
                };
                let r = summarize(&film, &sim.run());
                add(&mut sum, &r);
            }
            print_row(a.name, &sum);
            add(&mut overall[ai], &sum);
        }
    }
    println!("\nall traces");
    header();
    for (a, s) in algos.iter().zip(overall.iter()) {
        print_row(a.name, s);
    }
}
