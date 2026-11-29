//! Where decoded-to-be units go: LG's media pipeline on the TV, or
//! [`MockSink`] on the PC, a stand-in decoder that keeps a playback clock
//! and checks what it is fed.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::media::{secs, Codec, Ns, Unit, SECOND};

#[derive(Clone, Debug, PartialEq)]
pub struct StreamInfo {
    pub video: Codec,
    /// The largest variant (a decoder declared for it switches seamlessly
    /// to smaller ones).
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
    pub hdr: bool,
    pub audio: Option<AudioInfo>,
    /// Where playback starts (a seek target or the resume position).
    pub start: Ns,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioInfo {
    pub codec: Codec,
    pub rate: u32,
    pub channels: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    Ok,
    /// Try the same unit again later.
    Full,
}

pub trait Sink: Send {
    fn open(&mut self, info: &StreamInfo) -> Result<(), String>;
    fn feed(&mut self, unit: &Unit) -> Result<Feed, String>;
    /// The media time on screen, None until playback has started.
    fn position(&mut self) -> Option<Ns>;
    /// Drop everything fed and continue from `to`; units from the keyframe
    /// before `to` follow.
    fn seek(&mut self, to: Ns) -> Result<(), String>;
    fn pause(&mut self);
    fn play(&mut self);
    /// No more units will come.
    /// Where the video goes on screen (1920×1080 coordinates).
    fn set_window(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {}
    fn end_of_stream(&mut self);
    fn ended(&mut self) -> bool;
    fn close(&mut self);
}

/// What the mock saw, for tests and the command-line player.
#[derive(Clone, Debug, Default)]
pub struct MockReport {
    pub opened: Option<StreamInfo>,
    pub video_units: usize,
    pub audio_units: usize,
    pub bytes: u64,
    /// First video unit fed after open/seek: (dts, key).
    pub first_video: Vec<(Ns, bool)>,
    /// Audio discontinuities other than at open/seek: (time, gap ns; < 0 is
    /// an overlap).
    pub audio_gaps: Vec<(Ns, Ns)>,
    /// Audio codec changes: (time, from, to).
    pub audio_codec_changes: Vec<(Ns, Codec, Codec)>,
    /// Decode-order and keyframe problems.
    pub problems: Vec<String>,
    pub stalls: usize,
    pub seeks: usize,
    pub eos: bool,
    /// The first payload byte after each audio frame's header, for tests
    /// that tag tracks: (pts, tag).
    pub audio_tags: Vec<(Ns, u8)>,
    /// AAC channel counts in the order fed (each change once).
    pub aac_channels: Vec<u32>,
    /// First audio frame fed after open/seek: (target position, frame pts).
    pub first_audio: Vec<(Ns, Ns)>,
}

struct MockState {
    speed: f64,
    report: MockReport,
    playing: bool,
    paused: bool,
    pos: Ns,
    tick: Instant,
    video_end: Option<Ns>,
    audio_end: Option<Ns>,
    has_audio: bool,
    audio_codec: Option<Codec>,
    last_dts: Option<Ns>,
    expect_first: bool,
    expect_first_audio: bool,
    stalled: bool,
}

/// A decoder stand-in: plays at `speed` × real time from the moment it has
/// both video and audio covering the position, stalls when either runs
/// out, and records problems (decode order, audio gaps).
#[derive(Clone)]
pub struct MockSink {
    state: Arc<Mutex<MockState>>,
}

impl MockSink {
    pub fn new(speed: f64) -> Self {
        MockSink {
            state: Arc::new(Mutex::new(MockState {
                speed,
                report: MockReport::default(),
                playing: false,
                paused: false,
                pos: 0,
                tick: Instant::now(),
                video_end: None,
                audio_end: None,
                has_audio: false,
                audio_codec: None,
                last_dts: None,
                expect_first: true,
                expect_first_audio: true,
                stalled: false,
            })),
        }
    }

    pub fn report(&self) -> MockReport {
        self.state.lock().unwrap().report.clone()
    }
}

impl MockState {
    /// Advance the clock to now.
    fn update(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.tick).as_secs_f64();
        self.tick = now;
        let Some(video_end) = self.video_end else { return };
        let limit = match (self.has_audio, self.audio_end) {
            (true, Some(a)) => video_end.min(a),
            (true, None) => return,
            (false, _) => video_end,
        };
        if !self.playing {
            if limit > self.pos {
                self.playing = true;
            }
            return;
        }
        if self.paused {
            return;
        }
        let next = self.pos + (dt * self.speed * SECOND as f64) as Ns;
        if next > limit {
            if !self.stalled && !self.report.eos {
                self.stalled = true;
                self.report.stalls += 1;
            }
            self.pos = self.pos.max(limit);
        } else {
            self.stalled = false;
            self.pos = next;
        }
    }
}

impl Sink for MockSink {
    fn open(&mut self, info: &StreamInfo) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.report.opened = Some(info.clone());
        s.has_audio = info.audio.is_some();
        s.pos = info.start;
        s.tick = Instant::now();
        Ok(())
    }

    fn feed(&mut self, u: &Unit) -> Result<Feed, String> {
        let mut s = self.state.lock().unwrap();
        s.update();
        if s.report.opened.is_none() {
            return Err("fed before open".into());
        }
        // A real pipeline holds a few seconds; refuse beyond 10 s ahead.
        if u.dts > s.pos + 10 * SECOND && s.playing {
            return Ok(Feed::Full);
        }
        s.report.bytes += u.data.len() as u64;
        if u.codec.is_video() {
            s.report.video_units += 1;
            if s.expect_first {
                s.report.first_video.push((u.dts, u.key));
                s.expect_first = false;
                if !u.key {
                    s.report.problems.push(format!("first video unit at {:.3} is not a keyframe", secs(u.dts)));
                }
            } else if let Some(last) = s.last_dts {
                if u.dts <= last {
                    s.report.problems.push(format!("video dts {:.3} after {:.3}", secs(u.dts), secs(last)));
                }
            }
            s.last_dts = Some(u.dts);
            s.video_end = Some(s.video_end.map_or(u.pts + u.duration, |e| e.max(u.pts + u.duration)));
        } else {
            s.report.audio_units += 1;
            if s.expect_first_audio {
                s.expect_first_audio = false;
                let target = s.pos;
                s.report.first_audio.push((target, u.pts));
            }
            if let Some(c) = s.audio_codec.filter(|c| *c != u.codec) {
                s.report.audio_codec_changes.push((u.pts, c, u.codec));
            }
            s.audio_codec = Some(u.codec);
            if let Some(end) = s.audio_end {
                let gap = u.pts - end;
                // Allow rounding (< 1 ms).
                if gap.abs() > 1_000_000 {
                    s.report.audio_gaps.push((u.pts, gap));
                }
            }
            let tag = match u.codec {
                Codec::Aac => u.data.get(7).copied(),
                _ => u.data.get(8).copied(),
            };
            if let Some(t) = tag {
                s.report.audio_tags.push((u.pts, t));
            }
            if u.codec == Codec::Aac {
                let ch = crate::aac::channels(&u.data);
                if s.report.aac_channels.last() != Some(&ch) {
                    s.report.aac_channels.push(ch);
                }
            }
            s.audio_end = Some(u.pts + u.duration);
        }
        Ok(Feed::Ok)
    }

    fn position(&mut self) -> Option<Ns> {
        let mut s = self.state.lock().unwrap();
        s.update();
        s.playing.then_some(s.pos)
    }

    fn seek(&mut self, to: Ns) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.report.seeks += 1;
        s.pos = to;
        s.playing = false;
        s.stalled = false;
        s.video_end = None;
        s.audio_end = None;
        s.last_dts = None;
        s.expect_first = true;
        s.expect_first_audio = true;
        s.report.eos = false;
        s.tick = Instant::now();
        Ok(())
    }

    fn pause(&mut self) {
        let mut s = self.state.lock().unwrap();
        s.update();
        s.paused = true;
    }

    fn play(&mut self) {
        let mut s = self.state.lock().unwrap();
        s.update();
        s.paused = false;
    }

    fn end_of_stream(&mut self) {
        let mut s = self.state.lock().unwrap();
        s.report.eos = true;
    }

    fn ended(&mut self) -> bool {
        let mut s = self.state.lock().unwrap();
        s.update();
        s.report.eos && s.playing && s.video_end.map(|e| s.pos >= e).unwrap_or(true)
    }

    fn close(&mut self) {}
}
