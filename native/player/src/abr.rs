//! Adaptive bitrate: which video variant to fetch next, when to give up on a
//! download that would arrive too late, and which buffered segments to
//! fetch again at a higher quality.
//!
//! Two implementations behind one trait, so the simulator (native/abr-sim)
//! can compare them on the same network traces:
//!
//! - [`Mpc`], ours: predicts the download *time* of a given segment size
//!   (time to first byte + bytes ÷ throughput, discounted by recent
//!   prediction errors, as RobustMPC does) and plans the next segments by
//!   scoring every combination of variants for quality, stalls and switches.
//! - [`HlsJs`]: a model of hls.js 1.7's rule (two moving averages of
//!   throughput, 95% / 70% safety factors, abandoning late fragments), the
//!   player the web app uses today.
//!
//! No I/O and no clocks: callers pass in times and sizes.

use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct Level {
    /// Advertised bits per second (BANDWIDTH).
    pub bandwidth: f64,
    pub height: u32,
}

/// A finished download to learn from.
#[derive(Clone, Debug)]
pub struct Download {
    pub bytes: u64,
    /// Request start to first byte, seconds.
    pub ttfb: f64,
    /// First byte to last byte, seconds.
    pub transfer: f64,
    /// The video level, or None for audio.
    pub level: Option<usize>,
    /// The level's advertised bits per second (0 for audio).
    pub advertised: f64,
    /// Media seconds in the download.
    pub duration: f64,
}

/// What a decision needs to know.
#[derive(Clone, Debug)]
pub struct Ctx<'a> {
    pub levels: &'a [Level],
    /// Durations of the next video segments to fetch (at least one).
    pub next: &'a [f64],
    /// Seconds of video buffered ahead of the playhead.
    pub buffer: f64,
    /// The buffer's capacity in seconds (it stops filling there).
    pub buffer_max: f64,
    /// Level of the last video segment fetched.
    pub last: Option<usize>,
    /// Highest level allowed (manual cap, panel size).
    pub max_level: usize,
    /// Audio bits per second fetched alongside the video.
    pub audio_bps: f64,
    /// Playback hasn't started yet.
    pub starting: bool,
}

/// A download in progress.
#[derive(Clone, Debug)]
pub struct InFlight {
    pub level: usize,
    pub bytes: u64,
    pub total: Option<u64>,
    pub ttfb: f64,
    /// Seconds since the first byte (0 while waiting for it).
    pub transfer: f64,
    /// Seconds since the request (waiting included).
    pub elapsed: f64,
    pub duration: f64,
}

/// A buffered video segment not yet handed to the decoder.
#[derive(Clone, Debug)]
pub struct Queued {
    pub level: usize,
    /// Seconds from the playhead to the segment's start.
    pub ahead: f64,
    pub duration: f64,
}

pub trait Abr: Send {
    fn name(&self) -> &'static str;
    fn on_download(&mut self, d: &Download);
    /// The level for the next video segment.
    fn choose(&mut self, ctx: &Ctx) -> usize;
    /// While a video segment downloads: Some(level) to abort it and fetch
    /// the same segment at that (lower) level instead.
    fn abandon(&mut self, ctx: &Ctx, f: &InFlight) -> Option<usize>;
    /// While the buffer is full: Some((index into `queued`, level)) to fetch
    /// that segment again at a higher level.
    fn replace(&mut self, _ctx: &Ctx, _queued: &[Queued]) -> Option<(usize, usize)> {
        None
    }
    /// Current throughput estimate, bits per second (0 if none).
    fn bandwidth(&self) -> f64;
}

/// Learns how big segments really are compared with the advertised
/// bandwidth. Sizes swing with the scene (kino.watch's 4K segments run from
/// 0.5 to 13.6 MB), so the prediction is the larger of the recent scenes'
/// ratio and the long-run ratio, which starts from a prior of 1.0.
#[derive(Clone, Debug, Default)]
pub struct SizeModel {
    recent: VecDeque<f64>,
    sum: f64,
    count: f64,
}

impl SizeModel {
    const PRIOR: f64 = 1.0;
    const PRIOR_WEIGHT: f64 = 3.0;

    pub fn learn(&mut self, d: &Download) {
        if d.level.is_none() || d.duration <= 0.0 || d.advertised <= 0.0 {
            return;
        }
        let r = d.bytes as f64 * 8.0 / (d.advertised * d.duration);
        if r.is_finite() && r > 0.0 {
            self.recent.push_back(r);
            if self.recent.len() > 3 {
                self.recent.pop_front();
            }
            self.sum += r;
            self.count += 1.0;
        }
    }

    pub fn ratio(&self) -> f64 {
        let long = (self.sum + Self::PRIOR * Self::PRIOR_WEIGHT) / (self.count + Self::PRIOR_WEIGHT);
        if self.recent.is_empty() {
            return long;
        }
        let recent = self.recent.iter().sum::<f64>() / self.recent.len() as f64;
        recent.max(long)
    }

    /// Predicted bytes of a segment.
    pub fn bytes(&self, level: &Level, duration: f64) -> f64 {
        self.ratio() * level.bandwidth * duration / 8.0
    }
}

// ---------------------------------------------------------------- ours

#[derive(Clone, Debug)]
pub struct MpcParams {
    /// Segments planned ahead.
    pub horizon: usize,
    /// Penalty per second of stall (utility of a segment is ln(bw/bw_min)
    /// per 10 s, so ~2.3 for kino's 4K over its lowest level).
    pub stall: f64,
    /// Penalty per second of startup delay.
    pub startup: f64,
    /// Penalty per unit of utility change between segments.
    pub switch: f64,
    /// Seconds of buffer the plan should keep at its end; each missing
    /// second costs `reserve_cost`.
    pub reserve: f64,
    pub reserve_cost: f64,
    /// Minimum buffer before replacing queued segments, seconds.
    pub replace_min_buffer: f64,
    /// Keep the last level while its next segment would arrive with this
    /// many seconds of buffer to spare: a plan's cheap first segment only
    /// buys buffer that isn't needed yet, at the cost of a visible dip.
    pub hold_floor: f64,
}

impl Default for MpcParams {
    fn default() -> Self {
        MpcParams { horizon: 5, stall: 4.0, startup: 0.5, switch: 0.5, reserve: 60.0, reserve_cost: 0.15, replace_min_buffer: 40.0, hold_floor: 40.0 }
    }
}

/// Throughput and time-to-first-byte estimates from recent downloads.
#[derive(Clone, Debug)]
pub struct Estimator {
    samples: VecDeque<(f64, f64, f64)>, // (bits, transfer s, ttfb s)
    errors: VecDeque<f64>,
    initial: Option<f64>,
}

impl Estimator {
    const WINDOW: usize = 5;

    pub fn new(initial_bps: Option<f64>) -> Self {
        Estimator { samples: VecDeque::new(), errors: VecDeque::new(), initial: initial_bps.filter(|b| *b > 0.0) }
    }

    pub fn add(&mut self, d: &Download) {
        // Tiny downloads say more about latency than throughput.
        if d.bytes < 32 * 1024 || d.transfer <= 0.0 {
            if d.ttfb > 0.0 {
                self.samples.push_back((0.0, 0.0, d.ttfb));
                self.trim();
            }
            return;
        }
        let actual = d.bytes as f64 * 8.0 / d.transfer.max(0.005);
        if let Some(pred) = self.throughput() {
            self.errors.push_back(((pred - actual) / actual).abs());
            if self.errors.len() > Self::WINDOW {
                self.errors.pop_front();
            }
        }
        self.samples.push_back((d.bytes as f64 * 8.0, d.transfer.max(0.005), d.ttfb));
        self.trim();
    }

    fn trim(&mut self) {
        while self.samples.len() > Self::WINDOW {
            self.samples.pop_front();
        }
    }

    /// Bits over transfer time of the recent downloads (a byte-weighted
    /// harmonic mean of their rates).
    pub fn throughput(&self) -> Option<f64> {
        let (bits, secs) = self.samples.iter().fold((0.0, 0.0), |a, s| (a.0 + s.0, a.1 + s.1));
        if secs > 0.0 {
            Some(bits / secs)
        } else {
            self.initial
        }
    }

    /// Throughput lowered by the largest recent prediction error.
    pub fn robust(&self) -> Option<f64> {
        // Until a few predictions have been checked, assume they're off by half.
        let seen = self.errors.iter().cloned().fold(0.0, f64::max);
        let err = if self.errors.len() < 3 { seen.max(0.5) } else { seen };
        self.throughput().map(|t| t / (1.0 + err))
    }

    pub fn ttfb(&self) -> f64 {
        let mut v: Vec<f64> = self.samples.iter().map(|s| s.2).filter(|t| *t > 0.0).collect();
        if v.is_empty() {
            return 0.15;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }
}

pub struct Mpc {
    pub params: MpcParams,
    est: Estimator,
    sizes: SizeModel,
}

impl Mpc {
    pub fn new(params: MpcParams, initial_bps: Option<f64>) -> Self {
        Mpc { params, est: Estimator::new(initial_bps), sizes: SizeModel::default() }
    }

    fn utility(levels: &[Level], l: usize) -> f64 {
        (levels[l].bandwidth / levels[0].bandwidth).ln()
    }

    /// Seconds to download a segment of `level` lasting `d` (plus its audio).
    fn fetch_time(&self, ctx: &Ctx, rate: f64, level: usize, d: f64) -> f64 {
        let bits = self.sizes.bytes(&ctx.levels[level], d) * 8.0 + ctx.audio_bps * d;
        self.est.ttfb() + bits / rate
    }

    /// The best plan's first level and its score.
    fn plan(&self, ctx: &Ctx, buffer: f64, last: Option<usize>, starting: bool) -> usize {
        let top = ctx.max_level.min(ctx.levels.len() - 1);
        let Some(rate) = self.est.robust() else { return 0 };
        let steps = ctx.next.len().min(self.params.horizon).max(1);
        let durations: Vec<f64> = (0..steps).map(|k| *ctx.next.get(k).unwrap_or(&10.0)).collect();
        // fetch_time per (step, level), computed once.
        let times: Vec<Vec<f64>> = durations.iter().map(|d| (0..=top).map(|l| self.fetch_time(ctx, rate, l, *d)).collect()).collect();
        let util: Vec<f64> = (0..=top).map(|l| Self::utility(ctx.levels, l)).collect();
        let p = &self.params;
        let mut best = (f64::NEG_INFINITY, 0usize);
        let mut seq = vec![0usize; steps];
        loop {
            // Score this sequence.
            let mut b = buffer;
            let mut score = 0.0;
            let mut prev = last.map(|l| util[l.min(top)]);
            for k in 0..steps {
                let l = seq[k];
                let t = times[k][l];
                let stall = (t - b).max(0.0);
                score -= stall * if starting && k == 0 { p.startup } else { p.stall };
                b = (b - t).max(0.0) + durations[k];
                if b > ctx.buffer_max {
                    b = ctx.buffer_max;
                }
                score += util[l] * durations[k] / 10.0;
                if let Some(q) = prev {
                    score -= p.switch * (util[l] - q).abs();
                }
                prev = Some(util[l]);
            }
            score -= p.reserve_cost * (p.reserve.min(ctx.buffer_max) - b).max(0.0);
            // Prefer higher first steps on ties (later sequences win).
            if score >= best.0 {
                best = (score, seq[0]);
            }
            // Next sequence (odometer).
            let mut k = steps;
            loop {
                if k == 0 {
                    return best.1;
                }
                k -= 1;
                if seq[k] < top {
                    seq[k] += 1;
                    for s in seq.iter_mut().skip(k + 1) {
                        *s = 0;
                    }
                    break;
                }
            }
        }
    }
}

impl Abr for Mpc {
    fn name(&self) -> &'static str {
        "mpc"
    }

    fn on_download(&mut self, d: &Download) {
        self.est.add(d);
        self.sizes.learn(d);
    }

    fn choose(&mut self, ctx: &Ctx) -> usize {
        let l = self.plan(ctx, ctx.buffer, ctx.last, ctx.starting);
        match ctx.last {
            // Keep the current level while it would still arrive with
            // `hold_floor` seconds to spare.
            Some(last) if l < last && last <= ctx.max_level.min(ctx.levels.len() - 1) => match self.est.robust() {
                Some(rate) if ctx.buffer - self.fetch_time(ctx, rate, last, *ctx.next.first().unwrap_or(&10.0)) >= self.params.hold_floor => last,
                _ => l,
            },
            _ => l,
        }
    }

    fn abandon(&mut self, ctx: &Ctx, f: &InFlight) -> Option<usize> {
        if f.level == 0 || f.elapsed < 0.5 {
            return None;
        }
        // The rate so far; before the first byte, what waiting already cost.
        let rate = if f.transfer > 0.2 && f.bytes > 0 { f.bytes as f64 * 8.0 / f.transfer } else { self.est.robust()? };
        let total = f.total.map(|t| t as f64).unwrap_or_else(|| self.sizes.bytes(&ctx.levels[f.level], f.duration));
        let remaining = (total - f.bytes as f64).max(0.0) * 8.0 / rate + if f.transfer > 0.0 { 0.0 } else { self.est.ttfb() };
        // At the start, a few seconds of waiting are fine.
        let slack = if ctx.starting { 3.0 } else { ctx.buffer - 1.0 };
        if remaining <= slack {
            return None;
        }
        // The best lower level that would arrive in time from scratch.
        let fresh = |l: usize| self.est.ttfb() + (self.sizes.bytes(&ctx.levels[l], f.duration) * 8.0 + ctx.audio_bps * f.duration) / rate;
        let pick = (0..f.level).rev().find(|&l| fresh(l) <= slack).unwrap_or(0);
        (fresh(pick) < remaining * 0.7).then_some(pick)
    }

    fn replace(&mut self, ctx: &Ctx, queued: &[Queued]) -> Option<(usize, usize)> {
        if ctx.buffer < self.params.replace_min_buffer || queued.is_empty() {
            return None;
        }
        let rate = self.est.robust()?;
        // What we'd fetch now with the buffer at its usual level.
        let target = self.plan(ctx, ctx.buffer.min(ctx.buffer_max), ctx.last, false);
        queued.iter().enumerate().find_map(|(i, q)| {
            let t = self.fetch_time(ctx, rate, target, q.duration);
            // Room to finish well before the decoder needs it, and cheap
            // relative to the buffer.
            (q.level < target && q.ahead > 2.0 * t + 10.0 && t < 0.25 * ctx.buffer).then_some((i, target))
        })
    }

    fn bandwidth(&self) -> f64 {
        self.est.throughput().unwrap_or(0.0)
    }
}

// --------------------------------------------------------------- hls.js

/// hls.js's EWMA with download time as the weight.
#[derive(Clone, Debug)]
struct Ewma {
    alpha: f64,
    estimate: f64,
    total_weight: f64,
}

impl Ewma {
    fn new(half_life: f64) -> Self {
        Ewma { alpha: (0.5f64.ln() / half_life).exp(), estimate: 0.0, total_weight: 0.0 }
    }

    fn sample(&mut self, weight: f64, value: f64) {
        let adj = self.alpha.powf(weight);
        self.estimate = value * (1.0 - adj) + adj * self.estimate;
        self.total_weight += weight;
    }

    fn get(&self) -> f64 {
        let zero = 1.0 - self.alpha.powf(self.total_weight);
        if zero > 0.0 {
            self.estimate / zero
        } else {
            self.estimate
        }
    }
}

/// A model of hls.js 1.7's ABR with the web app's settings (30 s buffer).
pub struct HlsJs {
    fast: Ewma,
    slow: Ewma,
    ttfb: Ewma,
    default_estimate: f64,
}

impl HlsJs {
    pub fn new() -> Self {
        HlsJs { fast: Ewma::new(3.0), slow: Ewma::new(9.0), ttfb: Ewma::new(3.0), default_estimate: 500_000.0 }
    }

    fn estimate(&self) -> f64 {
        if self.fast.total_weight >= 0.001 {
            self.fast.get().min(self.slow.get())
        } else {
            self.default_estimate
        }
    }

    fn ttfb_estimate(&self) -> f64 {
        if self.ttfb.total_weight > 0.0 {
            self.ttfb.get()
        } else {
            0.1
        }
    }

    /// hls.js findBestLevel: the highest level whose bitrate fits the
    /// adjusted estimate and whose fetch ends within the allowed delay.
    fn find_best(&self, ctx: &Ctx, bw: f64, starvation: f64, max_starvation: f64, factor: f64, up_factor: f64) -> Option<usize> {
        let top = ctx.max_level.min(ctx.levels.len() - 1);
        let base = ctx.last.unwrap_or(0);
        let duration = ctx.next.first().copied().unwrap_or(10.0);
        (0..=top).rev().find(|&i| {
            let adjusted = bw * if i > base { up_factor } else { factor };
            let bitrate = ctx.levels[i].bandwidth;
            let fetch = self.ttfb_estimate() + bitrate * duration / adjusted;
            adjusted >= bitrate && fetch < starvation + max_starvation
        })
    }
}

impl Default for HlsJs {
    fn default() -> Self {
        Self::new()
    }
}

impl Abr for HlsJs {
    fn name(&self) -> &'static str {
        "hls.js"
    }

    fn on_download(&mut self, d: &Download) {
        // hls.js samples main (video) fragments only.
        if d.level.is_none() {
            return;
        }
        let secs = d.transfer.max(0.05);
        self.fast.sample(secs, d.bytes as f64 * 8.0 / secs);
        self.slow.sample(secs, d.bytes as f64 * 8.0 / secs);
        self.ttfb.sample(1.0, d.ttfb);
    }

    fn choose(&mut self, ctx: &Ctx) -> usize {
        if ctx.last.is_none() {
            // The first fragment doubles as a bitrate test at the lowest level.
            return 0;
        }
        let bw = self.estimate();
        if ctx.buffer > 0.0 {
            if let Some(l) = self.find_best(ctx, bw, ctx.buffer, 0.0, 0.95, 0.7) {
                return l;
            }
        }
        let max_starvation = ctx.next.first().copied().unwrap_or(10.0).min(4.0);
        self.find_best(ctx, bw, ctx.buffer, max_starvation, 0.95, 0.7).unwrap_or(0)
    }

    fn abandon(&mut self, ctx: &Ctx, f: &InFlight) -> Option<usize> {
        if f.level == 0 || f.elapsed < 0.5 || f.bytes == 0 || f.transfer <= 0.0 {
            return None;
        }
        let rate = (f.bytes as f64 * 8.0 / f.transfer).max(8.0);
        let expected = f.total.map(|t| t as f64 * 8.0).unwrap_or(ctx.levels[f.level].bandwidth * f.duration);
        let left = (expected - f.bytes as f64 * 8.0).max(0.0) / rate;
        if ctx.buffer >= left {
            return None;
        }
        let next = (0..f.level).rev().find(|&l| self.ttfb_estimate() + ctx.levels[l].bandwidth * f.duration / (0.8 * rate) < ctx.buffer);
        let l = next.unwrap_or(0);
        let t = self.ttfb_estimate() + ctx.levels[l].bandwidth * f.duration / (0.8 * rate);
        if t >= left {
            return None;
        }
        // hls.js also feeds the partial load into its estimate.
        self.fast.sample(f.elapsed, f.bytes as f64 * 8.0 / f.elapsed);
        self.slow.sample(f.elapsed, f.bytes as f64 * 8.0 / f.elapsed);
        Some(l)
    }

    fn bandwidth(&self) -> f64 {
        self.estimate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kino_levels() -> Vec<Level> {
        [(546_007.0, 378), (1_141_197.0, 672), (2_040_570.0, 1008), (5_655_256.0, 2016)]
            .iter()
            .map(|&(bandwidth, height)| Level { bandwidth, height })
            .collect()
    }

    fn ctx<'a>(levels: &'a [Level], next: &'a [f64], buffer: f64, last: Option<usize>) -> Ctx<'a> {
        Ctx { levels, next, buffer, buffer_max: 600.0, last, max_level: levels.len() - 1, audio_bps: 330_000.0, starting: false }
    }

    /// Feed `n` downloads of 10 s video at level `l` over a link of `bps`.
    fn warm(abr: &mut dyn Abr, levels: &[Level], bps: f64, l: usize, n: usize) {
        for _ in 0..n {
            let bytes = (1.4 * levels[l].bandwidth * 10.0 / 8.0) as u64;
            abr.on_download(&Download { bytes, ttfb: 0.08, transfer: bytes as f64 * 8.0 / bps, level: Some(l), advertised: levels[l].bandwidth, duration: 10.0 });
        }
    }

    #[test]
    fn mpc_follows_bandwidth() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let mut fast = Mpc::new(MpcParams::default(), None);
        warm(&mut fast, &levels, 50e6, 2, 5);
        assert_eq!(fast.choose(&ctx(&levels, &next, 30.0, Some(2))), 3);
        let mut slow = Mpc::new(MpcParams::default(), None);
        warm(&mut slow, &levels, 1.5e6, 0, 5);
        assert_eq!(slow.choose(&ctx(&levels, &next, 30.0, Some(0))), 0);
        // In between: a level whose real bitrate fits (~1.4 × 1.14 Mbps + audio).
        let mut mid = Mpc::new(MpcParams::default(), None);
        warm(&mut mid, &levels, 3.0e6, 1, 5);
        assert_eq!(mid.choose(&ctx(&levels, &next, 30.0, Some(1))), 1);
    }

    #[test]
    fn mpc_spends_a_large_buffer_on_quality() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let mut abr = Mpc::new(MpcParams::default(), None);
        warm(&mut abr, &levels, 4.0e6, 1, 5);
        // 4 Mbps can't sustain 4K (~8 Mbps real), but 5 minutes of buffer can.
        assert_eq!(abr.choose(&ctx(&levels, &next, 300.0, Some(3))), 3);
        assert!(abr.choose(&ctx(&levels, &next, 8.0, Some(2))) <= 2);
    }

    #[test]
    fn mpc_rides_out_a_dip_on_a_full_buffer() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let dip = |params: MpcParams, buffer: f64| {
            let mut abr = Mpc::new(params, None);
            warm(&mut abr, &levels, 12e6, 3, 5);
            warm(&mut abr, &levels, 3.5e6, 3, 1);
            abr.choose(&ctx(&levels, &next, buffer, Some(3)))
        };
        // The plan alone would dip for a segment; 90 s buffered can take it.
        assert!(dip(MpcParams { hold_floor: f64::INFINITY, ..MpcParams::default() }, 90.0) < 3);
        assert_eq!(dip(MpcParams::default(), 90.0), 3);
        // Short of buffer it still steps down.
        assert!(dip(MpcParams::default(), 55.0) < 3);
    }

    #[test]
    fn mpc_starts_from_the_remembered_bandwidth() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let mut c = ctx(&levels, &next, 0.0, None);
        c.starting = true;
        assert_eq!(Mpc::new(MpcParams::default(), None).choose(&c), 0);
        assert!(Mpc::new(MpcParams::default(), Some(60e6)).choose(&c) >= 2);
    }

    #[test]
    fn mpc_abandons_a_late_download() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let mut abr = Mpc::new(MpcParams::default(), None);
        warm(&mut abr, &levels, 20e6, 3, 5);
        let c = ctx(&levels, &next, 6.0, Some(3));
        // 4K segment (~10 MB) arriving at 1 Mbps with 6 s of buffer.
        let f = InFlight { level: 3, bytes: 250_000, total: Some(10_000_000), ttfb: 0.1, transfer: 2.0, elapsed: 2.1, duration: 10.4 };
        let to = abr.abandon(&c, &f).expect("abandon");
        assert!(to < 2, "{}", to);
        // The same with plenty of buffer: keep going.
        assert_eq!(abr.abandon(&ctx(&levels, &next, 200.0, Some(3)), &f), None);
    }

    #[test]
    fn mpc_replaces_low_segments_when_there_is_time() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let mut abr = Mpc::new(MpcParams::default(), None);
        warm(&mut abr, &levels, 40e6, 3, 5);
        let queued: Vec<Queued> = (0..10).map(|i| Queued { level: if i < 6 { 3 } else { 0 }, ahead: 3.0 + i as f64 * 10.4, duration: 10.4 }).collect();
        let c = ctx(&levels, &next, 104.0, Some(3));
        assert_eq!(abr.replace(&c, &queued), Some((6, 3)));
        assert_eq!(abr.replace(&ctx(&levels, &next, 20.0, Some(3)), &queued), None);
    }

    #[test]
    fn hlsjs_model() {
        let levels = kino_levels();
        let next = [10.4; 5];
        let mut abr = HlsJs::new();
        assert_eq!(abr.choose(&ctx(&levels, &next, 0.0, None)), 0);
        warm(&mut abr, &levels, 20e6, 0, 3);
        // 20 Mbps × 0.7 = 14 Mbps fits the advertised 5.7 Mbps of 4K.
        assert_eq!(abr.choose(&ctx(&levels, &next, 10.0, Some(0))), 3);
        // 1.5 Mbps: going up needs 0.7 × 1.5 ≥ 1.14, staying needs 0.95 × 1.5.
        let mut slow = HlsJs::new();
        warm(&mut slow, &levels, 1.5e6, 0, 3);
        assert_eq!(slow.choose(&ctx(&levels, &next, 10.0, Some(0))), 0);
        assert_eq!(slow.choose(&ctx(&levels, &next, 10.0, Some(1))), 1);
    }

    #[test]
    fn ewma_matches_hlsjs_bias_correction() {
        let mut e = Ewma::new(3.0);
        e.sample(1.0, 1000.0);
        assert!((e.get() - 1000.0).abs() < 1e-6);
        e.sample(3.0, 2000.0);
        assert!(e.get() > 1000.0 && e.get() < 2000.0);
    }
}
