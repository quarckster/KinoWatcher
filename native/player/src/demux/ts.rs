//! MPEG-TS for HLS: audio segments (AAC in ADTS, AC3, E-AC3) split into
//! frames with their own timestamps, and H.264/HEVC video access units for
//! titles whose video is in TS.

use crate::media::{Codec, Ns, Unit, SECOND};

const PTS_HZ: i64 = 90_000;
const PTS_WRAP: i64 = 1 << 33;

/// One PES packet of the selected stream.
struct Pes {
    pts: Option<i64>,
    dts: Option<i64>,
    data: Vec<u8>,
}

fn read_ts(d: &[u8]) -> i64 {
    (((d[0] >> 1) & 0x07) as i64) << 30 | (d[1] as i64) << 22 | ((d[2] >> 1) as i64) << 15 | (d[3] as i64) << 7 | (d[4] >> 1) as i64
}

/// PES packets of the first stream whose id matches `want`.
fn pes_packets(buf: &[u8], want: impl Fn(u8) -> bool) -> Vec<Pes> {
    let mut pid_sel: Option<u16> = None;
    let mut out = Vec::new();
    let mut cur: Option<Pes> = None;
    for pkt in buf.chunks_exact(188) {
        if pkt[0] != 0x47 {
            continue;
        }
        let pusi = pkt[1] & 0x40 != 0;
        let pid = (((pkt[1] & 0x1f) as u16) << 8) | pkt[2] as u16;
        let afc = (pkt[3] >> 4) & 3;
        let mut p = 4;
        if afc & 2 != 0 {
            p += 1 + pkt[4] as usize;
        }
        if afc & 1 == 0 || p >= 188 {
            continue;
        }
        let data = &pkt[p..];
        let starts_pes = pusi && data.len() >= 9 && data[0] == 0 && data[1] == 0 && data[2] == 1;
        if starts_pes && pid_sel.is_none() && want(data[3]) {
            pid_sel = Some(pid);
        }
        if Some(pid) != pid_sel {
            continue;
        }
        if starts_pes {
            if let Some(p) = cur.take() {
                out.push(p);
            }
            let flags = data[7] >> 6;
            let hdr = (9 + data[8] as usize).min(data.len());
            let pts = if flags & 2 != 0 && data.len() >= 14 { Some(read_ts(&data[9..])) } else { None };
            let dts = if flags == 3 && data.len() >= 19 { Some(read_ts(&data[14..])) } else { pts };
            cur = Some(Pes { pts, dts, data: data[hdr..].to_vec() });
        } else if let Some(c) = cur.as_mut() {
            c.data.extend_from_slice(data);
        }
    }
    if let Some(p) = cur {
        out.push(p);
    }
    out
}

/// A 90 kHz timestamp (33 bits, wrapping every ~26.5 h) in ns, choosing the
/// wrap closest to `near`.
pub fn pts_ns(pts: i64, near: Ns) -> Ns {
    let near90 = (near as i128 * PTS_HZ as i128 / SECOND as i128) as i64;
    let base = near90 - near90.rem_euclid(PTS_WRAP);
    let candidates = [base - PTS_WRAP + pts, base + pts, base + PTS_WRAP + pts];
    let best = candidates.iter().copied().min_by_key(|c| (c - near90).abs()).unwrap();
    (best as i128 * SECOND as i128 / PTS_HZ as i128) as Ns
}

/// Size, sample count and sample rate of the audio frame at the start of `b`.
pub fn frame_info(b: &[u8]) -> Option<(Codec, usize, u32, u32)> {
    if b.len() >= 7 && b[0] == 0xff && b[1] & 0xf6 == 0xf0 {
        // ADTS (layer bits must be 0).
        const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
        let len = (((b[3] & 3) as usize) << 11) | ((b[4] as usize) << 3) | ((b[5] as usize) >> 5);
        let rate = *RATES.get(((b[2] >> 2) & 0xf) as usize)?;
        let blocks = (b[6] & 3) as u32 + 1;
        return (len >= 7).then_some((Codec::Aac, len, 1024 * blocks, rate));
    }
    if b.len() >= 6 && b[0] == 0x0b && b[1] == 0x77 {
        let bsid = b[5] >> 3;
        if bsid <= 10 {
            // AC3: frame size from fscod / frmsizecod, in 16-bit words.
            const W48: [u16; 19] = [64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 640, 768, 896, 1024, 1152, 1280];
            const W32: [u16; 19] = [96, 120, 144, 168, 192, 240, 288, 336, 384, 480, 576, 672, 768, 960, 1152, 1344, 1536, 1728, 1920];
            const W44: [u16; 19] = [69, 87, 104, 121, 139, 174, 208, 243, 278, 348, 417, 487, 557, 696, 835, 975, 1114, 1253, 1393];
            let fscod = b[4] >> 6;
            let code = (b[4] & 0x3f) as usize;
            if code >= 38 {
                return None;
            }
            let (words, rate) = match fscod {
                0 => (W48[code / 2] as usize, 48000),
                1 => (W44[code / 2] as usize + (code & 1), 44100),
                2 => (W32[code / 2] as usize, 32000),
                _ => return None,
            };
            return Some((Codec::Ac3, words * 2, 1536, rate));
        }
        if bsid <= 16 {
            // E-AC3: frmsiz (words - 1), fscod / numblkscod.
            let words = ((((b[2] & 7) as usize) << 8) | b[3] as usize) + 1;
            let fscod = b[4] >> 6;
            let (rate, blocks) = if fscod == 3 {
                ([24000, 22050, 16000, 0][((b[4] >> 4) & 3) as usize], 6)
            } else {
                ([48000, 44100, 32000][fscod as usize], [1, 2, 3, 6][((b[4] >> 4) & 3) as usize])
            };
            return (rate > 0).then_some((Codec::Eac3, words * 2, 256 * blocks, rate));
        }
    }
    None
}

/// Codec, sample rate and channel count of the audio frame at the start of
/// `b` (what a decoder needs to be opened with).
pub fn audio_format(b: &[u8]) -> Option<(Codec, u32, u32)> {
    const ACMOD: [u32; 8] = [2, 1, 2, 3, 3, 4, 4, 5];
    let (codec, _, _, rate) = frame_info(b)?;
    let channels = match codec {
        Codec::Aac => match (((b[2] & 1) as u32) << 2) | (b[3] >> 6) as u32 {
            7 => 8,
            c => c,
        },
        Codec::Ac3 => {
            if b.len() < 8 {
                return None;
            }
            // acmod, then optional mix levels, then lfeon.
            let bits = u16::from_be_bytes([b[6], b[7]]);
            let acmod = (bits >> 13) as usize;
            let mut pos = 3;
            if acmod & 1 != 0 && acmod != 1 {
                pos += 2;
            }
            if acmod & 4 != 0 {
                pos += 2;
            }
            if acmod == 2 {
                pos += 2;
            }
            let lfe = (bits >> (15 - pos)) & 1;
            ACMOD[acmod] + lfe as u32
        }
        Codec::Eac3 => ACMOD[((b[4] >> 1) & 7) as usize] + (b[4] & 1) as u32,
        _ => return None,
    };
    Some((codec, rate, channels))
}

/// Audio frames of the first audio stream in a TS segment, each with its
/// presentation time. A PES timestamp belongs to the first frame that starts
/// in that PES; later frames follow on by their sample count. `near` picks
/// the PTS wrap (the segment's expected time).
pub fn audio_units(buf: &[u8], near: Ns) -> Result<Vec<Unit>, String> {
    let packets = pes_packets(buf, |id| (0xc0..=0xdf).contains(&id) || id == 0xbd);
    // All payloads as one byte stream, with (offset, pts) for each PES.
    let mut data = Vec::new();
    let mut marks: Vec<(usize, Option<Ns>)> = Vec::new();
    for pes in packets {
        marks.push((data.len(), pes.pts.map(|p| pts_ns(p, near))));
        data.extend_from_slice(&pes.data);
    }
    let mut out: Vec<Unit> = Vec::new();
    let mut next_mark = 0;
    let mut i = 0;
    while i < data.len() {
        let Some((codec, len, samples, rate)) = frame_info(&data[i..]) else {
            i += 1;
            continue;
        };
        if i + len > data.len() {
            break;
        }
        // The newest PES that started at or before this frame, if unused.
        let mut stamp = None;
        while next_mark < marks.len() && marks[next_mark].0 <= i {
            stamp = marks[next_mark].1.or(stamp);
            next_mark += 1;
        }
        let pts = match stamp.or_else(|| out.last().map(|u| u.end())) {
            Some(p) => p,
            None => return Err("audio without timestamps".into()),
        };
        let duration = samples as i64 * SECOND / rate as i64;
        out.push(Unit { codec, pts, dts: pts, duration, key: true, data: data[i..i + len].to_vec() });
        i += len;
    }
    Ok(out)
}

/// The codec of a NAL unit stream: HEVC if any NAL type/layout fits HEVC
/// (parameter set types 32–34 with layer bits clear), else H.264.
fn guess_video_codec(au: &[u8]) -> Codec {
    let mut i = 0;
    while i + 4 < au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            let h = au[i + 3];
            let hevc_type = (h >> 1) & 0x3f;
            if h & 0x80 == 0 && (32..=34).contains(&hevc_type) && au[i + 4] == 1 {
                return Codec::H265;
            }
            if h & 0x1f == 7 {
                return Codec::H264;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    Codec::H264
}

fn is_key(codec: Codec, au: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            let h = au[i + 3];
            match codec {
                Codec::H265 if (16..=21).contains(&((h >> 1) & 0x3f)) => return true,
                Codec::H264 if h & 0x1f == 5 => return true,
                _ => {}
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

/// Video access units of the first video stream (one PES each, already
/// Annex B), with PTS/DTS. Durations come from the next unit's DTS; the
/// last one repeats the previous duration.
pub fn video_units(buf: &[u8], near: Ns) -> Result<Vec<Unit>, String> {
    let packets = pes_packets(buf, |id| (0xe0..=0xef).contains(&id));
    let codec = packets.iter().find(|p| !p.data.is_empty()).map(|p| guess_video_codec(&p.data)).unwrap_or(Codec::H264);
    let mut out: Vec<Unit> = Vec::new();
    for pes in packets {
        let (Some(pts), Some(dts)) = (pes.pts, pes.dts) else {
            // No timestamp: part of the previous access unit.
            if let Some(last) = out.last_mut() {
                last.data.extend_from_slice(&pes.data);
            }
            continue;
        };
        let dts = pts_ns(dts, near);
        let pts = pts_ns(pts, dts);
        out.push(Unit { codec, pts, dts, duration: 0, key: is_key(codec, &pes.data), data: pes.data });
    }
    for i in 0..out.len() {
        out[i].duration = if i + 1 < out.len() {
            out[i + 1].dts - out[i].dts
        } else if i > 0 {
            out[i - 1].duration
        } else {
            SECOND / 25
        };
    }
    if out.is_empty() {
        return Err("no video in TS segment".into());
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod build {
    //! A minimal TS writer for tests: one PES stream on PID 0x100.

    fn ts_field(prefix: u8, t: i64) -> [u8; 5] {
        [
            (prefix << 4) | (((t >> 30) & 7) as u8) << 1 | 1,
            (t >> 22) as u8,
            (((t >> 15) & 0x7f) as u8) << 1 | 1,
            (t >> 7) as u8,
            ((t & 0x7f) as u8) << 1 | 1,
        ]
    }

    /// TS packets for PES packets (stream id, pts, dts, payload).
    pub fn ts(stream_id: u8, pes: &[(i64, Option<i64>, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cc = 0u8;
        for (pts, dts, payload) in pes {
            let mut p = vec![0, 0, 1, stream_id, 0, 0, 0x80];
            match dts {
                Some(d) => {
                    p.extend_from_slice(&[0xc0, 10]);
                    p.extend_from_slice(&ts_field(3, *pts));
                    p.extend_from_slice(&ts_field(1, *d));
                }
                None => {
                    p.extend_from_slice(&[0x80, 5]);
                    p.extend_from_slice(&ts_field(2, *pts));
                }
            }
            p.extend_from_slice(payload);
            let mut first = true;
            for chunk in p.chunks(184) {
                let mut pkt = vec![0x47, if first { 0x41 } else { 0x01 }, 0x00];
                if chunk.len() == 184 {
                    pkt.push(0x10 | cc);
                    pkt.extend_from_slice(chunk);
                } else {
                    // Pad with an adaptation field.
                    let pad = 184 - chunk.len();
                    pkt.push(0x30 | cc);
                    pkt.push((pad - 1) as u8);
                    if pad > 1 {
                        pkt.push(0);
                        pkt.extend(std::iter::repeat(0xff).take(pad - 2));
                    }
                    pkt.extend_from_slice(chunk);
                }
                cc = (cc + 1) & 0xf;
                first = false;
                out.extend_from_slice(&pkt);
            }
        }
        out
    }

    /// An ADTS frame: AAC LC, 48 kHz, 6 channels, `len` bytes in total.
    pub fn adts(len: usize, fill: u8) -> Vec<u8> {
        let mut f = vec![0xff, 0xf1, (1 << 6) | (3 << 2) | 1, (2 << 6) | ((len >> 11) & 3) as u8, (len >> 3) as u8, ((len & 7) << 5) as u8 | 0x1f, 0xfc];
        f.resize(len, fill);
        f
    }

    /// An AC3 frame: 48 kHz, 448 kbps (1792 bytes).
    pub fn ac3(fill: u8) -> Vec<u8> {
        let mut f = vec![0x0b, 0x77, 0, 0, 0x1e, 8 << 3];
        f.resize(1792, fill);
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Ns = 1024 * SECOND / 48000;

    #[test]
    fn aac_frames_get_their_own_timestamps() {
        // Two PES packets of 3 frames each; the second frame of the second
        // PES straddles nothing; timestamps advance by 1024 samples.
        let pes1: Vec<u8> = (0..3).flat_map(|i| build::adts(200 + i, i as u8)).collect();
        let pes2: Vec<u8> = (0..3).flat_map(|i| build::adts(300 + i, 10 + i as u8)).collect();
        let pts0 = 10 * 90_000;
        let buf = build::ts(0xc0, &[(pts0, None, pes1), (pts0 + 3 * 1920, None, pes2)]);
        let units = audio_units(&buf, 10 * SECOND).unwrap();
        assert_eq!(units.len(), 6);
        assert!(units.iter().all(|u| u.codec == Codec::Aac));
        assert_eq!(units[0].pts, 10 * SECOND);
        assert_eq!(units[1].pts, 10 * SECOND + FRAME);
        assert_eq!(units[3].pts, pts_ns(pts0 + 3 * 1920, 10 * SECOND));
        assert_eq!(units[5].data.len(), 302);
    }

    #[test]
    fn frame_split_across_pes_keeps_its_pts() {
        let frames: Vec<Vec<u8>> = (0..4).map(|i| build::adts(500, i)).collect();
        let all: Vec<u8> = frames.concat();
        let (a, b) = all.split_at(1250); // frame 2 starts at 1000, split inside it
        let buf = build::ts(0xc0, &[(90_000, None, a.to_vec()), (90_000 + 3 * 1920, None, b.to_vec())]);
        let units = audio_units(&buf, SECOND).unwrap();
        assert_eq!(units.len(), 4);
        assert_eq!(units[2].pts, SECOND + 2 * FRAME);
        assert_eq!(units[2].data, frames[2]);
        assert_eq!(units[3].pts, pts_ns(90_000 + 3 * 1920, SECOND));
    }

    #[test]
    fn ac3_frames() {
        let pes: Vec<u8> = (0..3).flat_map(|i| build::ac3(i)).collect();
        let buf = build::ts(0xbd, &[(2 * 90_000, None, pes)]);
        let units = audio_units(&buf, 2 * SECOND).unwrap();
        assert_eq!(units.len(), 3);
        assert!(units.iter().all(|u| u.codec == Codec::Ac3 && u.data.len() == 1792));
        assert_eq!(units[1].pts - units[0].pts, 32_000_000);
    }

    #[test]
    fn audio_formats() {
        assert_eq!(audio_format(&build::adts(100, 0)), Some((Codec::Aac, 48000, 6)));
        // AC3 3/2 + LFE: acmod 7 (3 bits), cmixlev, surmixlev, lfeon = 1.
        let mut f = build::ac3(0);
        f[6] = 0xeb; // as in kino.watch's AC3 dubs
        f[7] = 0xf8;
        assert_eq!(audio_format(&f), Some((Codec::Ac3, 48000, 6)));
        f[6] = 0b0100_0000; // 2/0, dsurmod, lfeon = 0
        assert_eq!(audio_format(&f), Some((Codec::Ac3, 48000, 2)));
    }

    #[test]
    fn pts_wrap() {
        let wrap_ns = (1i64 << 33) * SECOND / 90_000;
        assert_eq!(pts_ns(90_000, SECOND), SECOND);
        // Just after a wrap, near a time just before it.
        assert_eq!(pts_ns(90_000, wrap_ns - SECOND), wrap_ns + SECOND);
        assert_eq!(pts_ns((1 << 33) - 90_000, wrap_ns + SECOND), wrap_ns - SECOND);
    }

    #[test]
    fn video_units_from_ts() {
        let idr = vec![0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x65, 2, 3];
        let p = vec![0, 0, 0, 1, 0x41, 9];
        let buf = build::ts(0xe0, &[(9000, Some(6000), idr), (6000, Some(9000), p.clone()), (12000, Some(12000), p)]);
        let units = video_units(&buf, 0).unwrap();
        assert_eq!(units.len(), 3);
        assert_eq!(units[0].codec, Codec::H264);
        assert!(units[0].key && !units[1].key);
        assert_eq!(units[0].dts, 6000 * SECOND / 90_000);
        assert_eq!(units[0].pts, 9000 * SECOND / 90_000);
        assert_eq!(units[0].duration, units[1].dts - units[0].dts);
        assert_eq!(units[2].duration, units[1].duration);
    }
}
