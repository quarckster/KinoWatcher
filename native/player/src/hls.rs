//! HLS playlists: the master (variants, audio and subtitle renditions) and
//! media playlists (segments with their media times), as kino.watch serves
//! them (HLS4: fMP4 video with an init segment, TS audio renditions).

use std::collections::HashMap;
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    /// BANDWIDTH, bits per second.
    pub bandwidth: u64,
    pub average_bandwidth: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub codecs: String,
    pub frame_rate: Option<f64>,
    /// VIDEO-RANGE: SDR, PQ (HDR10) or HLG.
    pub video_range: Option<String>,
    pub audio_group: Option<String>,
    pub subtitle_group: Option<String>,
    pub uri: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rendition {
    pub group: String,
    pub name: String,
    pub language: Option<String>,
    pub default: bool,
    pub forced: bool,
    pub channels: Option<String>,
    pub uri: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Master {
    /// Sorted by bandwidth, lowest first.
    pub variants: Vec<Variant>,
    pub audio: Vec<Rendition>,
    pub subtitles: Vec<Rendition>,
}

impl Master {
    /// Audio renditions of one group, in playlist order.
    pub fn audio_group(&self, group: &str) -> Vec<&Rendition> {
        self.audio.iter().filter(|r| r.group == group).collect()
    }

    /// The audio tracks to offer: the group of the best variant (kino.watch
    /// repeats the same tracks in every group).
    pub fn audio_tracks(&self) -> Vec<&Rendition> {
        match self.variants.last().and_then(|v| v.audio_group.as_deref()) {
            Some(g) => self.audio_group(g),
            None => Vec::new(),
        }
    }

    pub fn subtitle_tracks(&self) -> Vec<&Rendition> {
        match self.variants.last().and_then(|v| v.subtitle_group.as_deref()) {
            Some(g) => self.subtitles.iter().filter(|r| r.group == g).collect(),
            None => self.subtitles.iter().collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ByteRange {
    pub offset: u64,
    pub length: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub uri: String,
    /// Media time of the segment's start (sum of earlier EXTINF), seconds.
    pub start: f64,
    pub duration: f64,
    pub range: Option<ByteRange>,
    /// A discontinuity precedes this segment.
    pub discontinuity: bool,
}

impl Segment {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub target_duration: f64,
    /// The init segment (EXT-X-MAP) for fMP4.
    pub map: Option<(String, Option<ByteRange>)>,
    pub segments: Vec<Segment>,
    pub ended: bool,
}

impl Media {
    pub fn duration(&self) -> f64 {
        self.segments.last().map(|s| s.end()).unwrap_or(0.0)
    }

    /// Index of the segment containing media time `t` (clamped).
    pub fn segment_at(&self, t: f64) -> usize {
        match self.segments.iter().position(|s| s.end() > t) {
            Some(i) => i,
            None => self.segments.len().saturating_sub(1),
        }
    }
}

/// Attribute list `KEY=VALUE,KEY="quoted, value"`.
fn attributes(s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = s;
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq].trim().to_string();
        rest = &rest[eq + 1..];
        let value;
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            value = r[..end].to_string();
            rest = &r[(end + 1).min(r.len())..];
            rest = rest.strip_prefix(',').unwrap_or(rest);
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_string();
            rest = &rest[(end + 1).min(rest.len())..];
        }
        out.insert(key, value);
    }
    out
}

fn resolve(base: &Url, uri: &str) -> Result<String, String> {
    base.join(uri).map(|u| u.to_string()).map_err(|e| format!("bad URI {}: {}", uri, e))
}

fn byte_range(s: &str, next_offset: u64) -> Option<ByteRange> {
    let (len, off) = match s.split_once('@') {
        Some((l, o)) => (l.trim().parse().ok()?, o.trim().parse().ok()?),
        None => (s.trim().parse().ok()?, next_offset),
    };
    Some(ByteRange { offset: off, length: len })
}

fn lines(text: &str) -> Result<impl Iterator<Item = &str>, String> {
    let mut it = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).peekable();
    match it.peek() {
        Some(l) if l.trim_start_matches('\u{feff}') == "#EXTM3U" => Ok(it),
        _ => Err("not an M3U8 playlist".into()),
    }
}

pub fn parse_master(text: &str, base: &str) -> Result<Master, String> {
    let base = Url::parse(base).map_err(|e| e.to_string())?;
    let mut m = Master::default();
    let mut pending: Option<HashMap<String, String>> = None;
    for line in lines(text)? {
        if let Some(a) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(attributes(a));
        } else if let Some(a) = line.strip_prefix("#EXT-X-MEDIA:") {
            let a = attributes(a);
            let r = Rendition {
                group: a.get("GROUP-ID").cloned().unwrap_or_default(),
                name: a.get("NAME").cloned().unwrap_or_default(),
                language: a.get("LANGUAGE").cloned(),
                default: a.get("DEFAULT").map(|v| v == "YES").unwrap_or(false),
                forced: a.get("FORCED").map(|v| v == "YES").unwrap_or(false),
                channels: a.get("CHANNELS").cloned(),
                uri: a.get("URI").map(|u| resolve(&base, u)).transpose()?,
            };
            match a.get("TYPE").map(|s| s.as_str()) {
                Some("AUDIO") => m.audio.push(r),
                Some("SUBTITLES") => m.subtitles.push(r),
                _ => {}
            }
        } else if line.starts_with("#EXT-X-MEDIA-SEQUENCE") || line.starts_with("#EXTINF") {
            return Err("a media playlist, not a master".into());
        } else if !line.starts_with('#') {
            let Some(a) = pending.take() else { continue };
            let (width, height) = a
                .get("RESOLUTION")
                .and_then(|r| r.split_once('x'))
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .unwrap_or((0, 0));
            m.variants.push(Variant {
                bandwidth: a.get("BANDWIDTH").and_then(|b| b.parse().ok()).ok_or("variant without BANDWIDTH")?,
                average_bandwidth: a.get("AVERAGE-BANDWIDTH").and_then(|b| b.parse().ok()),
                width,
                height,
                codecs: a.get("CODECS").cloned().unwrap_or_default(),
                frame_rate: a.get("FRAME-RATE").and_then(|f| f.parse().ok()),
                video_range: a.get("VIDEO-RANGE").cloned(),
                audio_group: a.get("AUDIO").cloned(),
                subtitle_group: a.get("SUBTITLES").cloned(),
                uri: resolve(&base, line)?,
            });
        }
    }
    if m.variants.is_empty() {
        return Err("no variants in the master playlist".into());
    }
    m.variants.sort_by_key(|v| v.bandwidth);
    Ok(m)
}

pub fn parse_media(text: &str, base: &str) -> Result<Media, String> {
    let base = Url::parse(base).map_err(|e| e.to_string())?;
    let mut m = Media::default();
    let mut t = 0.0;
    let mut duration: Option<f64> = None;
    let mut range: Option<ByteRange> = None;
    let mut next_offset = 0;
    let mut discontinuity = false;
    for line in lines(text)? {
        if let Some(v) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            m.target_duration = v.trim().parse().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("#EXTINF:") {
            let d = v.split(',').next().unwrap_or("").trim();
            duration = Some(d.parse().map_err(|_| format!("bad EXTINF {}", v))?);
        } else if let Some(v) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            range = byte_range(v, next_offset);
        } else if let Some(a) = line.strip_prefix("#EXT-X-MAP:") {
            let a = attributes(a);
            let uri = resolve(&base, a.get("URI").ok_or("EXT-X-MAP without URI")?)?;
            m.map = Some((uri, a.get("BYTERANGE").and_then(|r| byte_range(r, 0))));
        } else if let Some(a) = line.strip_prefix("#EXT-X-KEY:") {
            let a = attributes(a);
            if a.get("METHOD").map(|v| v != "NONE").unwrap_or(false) {
                return Err("encrypted streams are not supported".into());
            }
        } else if line == "#EXT-X-DISCONTINUITY" {
            discontinuity = true;
        } else if line == "#EXT-X-ENDLIST" {
            m.ended = true;
        } else if line.starts_with("#EXT-X-STREAM-INF") {
            return Err("a master playlist, not a media playlist".into());
        } else if !line.starts_with('#') {
            let d = duration.take().ok_or("segment without EXTINF")?;
            if let Some(r) = &range {
                next_offset = r.offset + r.length;
            }
            m.segments.push(Segment { uri: resolve(&base, line)?, start: t, duration: d, range: range.take(), discontinuity });
            discontinuity = false;
            t += d;
        }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://cdn.example/hls/T/x/index.m3u8";

    #[test]
    fn kino_master() {
        let m = parse_master(include_str!("../tests/data/kino-master.m3u8"), BASE).unwrap();
        let heights: Vec<u32> = m.variants.iter().map(|v| v.height).collect();
        assert_eq!(heights, vec![378, 672, 1008, 2016]);
        let top = m.variants.last().unwrap();
        assert_eq!(top.bandwidth, 5_655_256);
        assert_eq!(top.codecs, "hvc1.2.4.L150.B0,mp4a.40.2");
        assert_eq!(top.video_range.as_deref(), Some("PQ"));
        assert_eq!(top.frame_rate, Some(23.976));
        assert_eq!(top.audio_group.as_deref(), Some("audio2160"));
        assert!(top.uri.ends_with("movie-2016.mp4/index-v1.m3u8?loc=nl"));
        assert_eq!(m.audio.len(), 64);
        let tracks = m.audio_tracks();
        assert_eq!(tracks.len(), 16);
        assert!(tracks[0].default);
        assert_eq!(tracks[0].name, "01. Дубляж. MovieDalen (RUS)");
        assert_eq!(tracks[15].name, "16. Дубляж. MovieDalen (RUS) AC3");
        assert_eq!(tracks[14].language.as_deref(), Some("eng"));
        assert_eq!(m.subtitle_tracks().len(), 47);
        assert!(m.subtitles[2].forced);
    }

    #[test]
    fn kino_media() {
        let v = parse_media(include_str!("../tests/data/kino-video.m3u8"), BASE).unwrap();
        assert!(v.ended);
        assert_eq!(v.target_duration, 10.0);
        assert_eq!(v.map.as_ref().unwrap().0, "https://cdn.example/hls/T/v/movie.mp4/init-v1.mp4");
        assert_eq!(v.segments.len(), 8);
        assert!((v.segments[3].start - 3.0 * 10.427).abs() < 1e-9);
        assert!((v.duration() - (7.0 * 10.427 + 4.421)).abs() < 1e-9);
        assert_eq!(v.segment_at(0.0), 0);
        assert_eq!(v.segment_at(10.427), 1);
        assert_eq!(v.segment_at(1e9), 7);
        let a = parse_media(include_str!("../tests/data/kino-audio.m3u8"), BASE).unwrap();
        assert!(a.map.is_none());
        assert!((a.segments[1].start - 10.005).abs() < 1e-9);
    }

    #[test]
    fn attributes_with_quoted_commas() {
        let a = attributes(r#"BANDWIDTH=10,CODECS="avc1.64001f,mp4a.40.2",RESOLUTION=1280x720,NAME="a, b""#);
        assert_eq!(a["CODECS"], "avc1.64001f,mp4a.40.2");
        assert_eq!(a["RESOLUTION"], "1280x720");
        assert_eq!(a["NAME"], "a, b");
    }

    #[test]
    fn relative_uris_byte_ranges_and_errors() {
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"720@0\"\n#EXTINF:6,\n#EXT-X-BYTERANGE:1000@720\nmain.mp4\n#EXTINF:6,\n#EXT-X-BYTERANGE:2000\nmain.mp4\n#EXT-X-DISCONTINUITY\n#EXTINF:3,\n../other/s.m4s\n";
        let m = parse_media(text, "https://h/a/b/index.m3u8").unwrap();
        assert_eq!(m.map, Some(("https://h/a/b/init.mp4".into(), Some(ByteRange { offset: 0, length: 720 }))));
        assert_eq!(m.segments[1].range, Some(ByteRange { offset: 1720, length: 2000 }));
        assert_eq!(m.segments[2].uri, "https://h/a/other/s.m4s");
        assert!(m.segments[2].discontinuity && !m.ended);
        assert!(parse_media("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n", "https://h/").is_err());
        assert!(parse_master("<html>", "https://h/").is_err());
        assert!(parse_master(text, "https://h/").is_err());
    }
}
