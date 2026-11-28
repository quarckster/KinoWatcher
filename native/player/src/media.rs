//! What the demuxers produce and the sink consumes.

/// Nanoseconds on the media timeline (fMP4 `tfdt` / MPEG-TS PTS time).
pub type Ns = i64;

pub const SECOND: Ns = 1_000_000_000;

pub fn secs(t: Ns) -> f64 {
    t as f64 / SECOND as f64
}

pub fn from_secs(s: f64) -> Ns {
    (s * SECOND as f64).round() as Ns
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
    Aac,
    Ac3,
    Eac3,
}

impl Codec {
    pub fn is_video(self) -> bool {
        matches!(self, Codec::H264 | Codec::H265)
    }
}

/// One access unit (video, Annex B) or one audio frame (ADTS, AC3 or E-AC3
/// sync frame), ready to feed to a hardware decoder.
#[derive(Clone, Debug)]
pub struct Unit {
    pub codec: Codec,
    /// Presentation time.
    pub pts: Ns,
    /// Decode time (equal to `pts` for audio).
    pub dts: Ns,
    pub duration: Ns,
    /// Video: a random access point (IDR / IRAP). Audio: always true.
    pub key: bool,
    pub data: Vec<u8>,
}

impl Unit {
    pub fn end(&self) -> Ns {
        self.pts + self.duration
    }
}
