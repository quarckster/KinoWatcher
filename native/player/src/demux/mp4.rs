//! Just enough fragmented MP4 for HLS video: the init segment (timescale,
//! HEVC/H.264 parameter sets, size) and media segments (moof/trun samples
//! with decode times, composition offsets and sync flags), turned into
//! Annex B access units for a hardware decoder.

use crate::media::{Codec, Ns, Unit, SECOND};

#[derive(Clone, Debug)]
pub struct Init {
    pub codec: Codec,
    pub timescale: u32,
    /// NAL length size in samples (usually 4).
    pub nal_len: usize,
    /// VPS/SPS/PPS (HEVC) or SPS/PPS (H.264), each without start code.
    pub param_sets: Vec<Vec<u8>>,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug)]
pub struct Sample<'a> {
    /// Decode time in timescale units.
    pub dts: u64,
    pub duration: u32,
    pub cto: i64,
    pub key: bool,
    /// Length-prefixed NAL units.
    pub data: &'a [u8],
}

fn u16be(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn u32be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn u64be(b: &[u8]) -> u64 {
    u64::from_be_bytes(b[..8].try_into().unwrap())
}

fn need(b: &[u8], n: usize, what: &str) -> Result<(), String> {
    if b.len() < n {
        Err(format!("{} truncated", what))
    } else {
        Ok(())
    }
}

/// Boxes in `buf`: (type, body, absolute offset of the box start).
fn boxes(buf: &[u8]) -> Vec<([u8; 4], &[u8], usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= buf.len() {
        let mut size = u32be(&buf[i..]) as usize;
        let kind = [buf[i + 4], buf[i + 5], buf[i + 6], buf[i + 7]];
        let mut hdr = 8;
        if size == 1 && i + 16 <= buf.len() {
            size = u64be(&buf[i + 8..]) as usize;
            hdr = 16;
        } else if size == 0 {
            size = buf.len() - i;
        }
        if size < hdr || i + size > buf.len() {
            break;
        }
        out.push((kind, &buf[i + hdr..i + size], i));
        i += size;
    }
    out
}

fn find<'a>(buf: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let mut cur = buf;
    for want in path {
        let (_, body, _) = boxes(cur).into_iter().find(|(k, _, _)| k == *want)?;
        cur = body;
    }
    Some(cur)
}

/// Parameter sets from an `hvcC` record.
fn hvcc_sets(b: &[u8]) -> Result<(usize, Vec<Vec<u8>>), String> {
    need(b, 23, "hvcC")?;
    let nal_len = (b[21] & 3) as usize + 1;
    let mut sets = Vec::new();
    let mut p = 23;
    for _ in 0..b[22] {
        need(b, p + 3, "hvcC array")?;
        let count = u16be(&b[p + 1..]) as usize;
        p += 3;
        for _ in 0..count {
            need(b, p + 2, "hvcC NAL")?;
            let len = u16be(&b[p..]) as usize;
            need(b, p + 2 + len, "hvcC NAL")?;
            sets.push(b[p + 2..p + 2 + len].to_vec());
            p += 2 + len;
        }
    }
    Ok((nal_len, sets))
}

/// Parameter sets from an `avcC` record.
fn avcc_sets(b: &[u8]) -> Result<(usize, Vec<Vec<u8>>), String> {
    need(b, 7, "avcC")?;
    let nal_len = (b[4] & 3) as usize + 1;
    let mut sets = Vec::new();
    let mut p = 5;
    for round in 0..2 {
        need(b, p + 1, "avcC")?;
        let count = if round == 0 { (b[p] & 0x1f) as usize } else { b[p] as usize };
        p += 1;
        for _ in 0..count {
            need(b, p + 2, "avcC NAL")?;
            let len = u16be(&b[p..]) as usize;
            need(b, p + 2 + len, "avcC NAL")?;
            sets.push(b[p + 2..p + 2 + len].to_vec());
            p += 2 + len;
        }
    }
    Ok((nal_len, sets))
}

pub fn parse_init(buf: &[u8]) -> Result<Init, String> {
    let mdhd = find(buf, &[b"moov", b"trak", b"mdia", b"mdhd"]).ok_or("no mdhd")?;
    need(mdhd, 24, "mdhd")?;
    let timescale = if mdhd[0] == 1 { u32be(&mdhd[20..]) } else { u32be(&mdhd[12..]) };
    if timescale == 0 {
        return Err("mdhd timescale 0".into());
    }
    let stsd = find(buf, &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"]).ok_or("no stsd")?;
    need(stsd, 8, "stsd")?;
    let (kind, entry, _) = boxes(&stsd[8..]).into_iter().next().ok_or("empty stsd")?;
    // VisualSampleEntry: 78 bytes of fields, then child boxes.
    need(entry, 78, "visual sample entry")?;
    let width = u16be(&entry[24..]);
    let height = u16be(&entry[26..]);
    let children = boxes(&entry[78..]);
    let (codec, (nal_len, param_sets)) = match &kind {
        b"hvc1" | b"hev1" => {
            let (_, b, _) = children.iter().find(|(k, _, _)| k == b"hvcC").ok_or("no hvcC")?;
            (Codec::H265, hvcc_sets(b)?)
        }
        b"avc1" | b"avc3" => {
            let (_, b, _) = children.iter().find(|(k, _, _)| k == b"avcC").ok_or("no avcC")?;
            (Codec::H264, avcc_sets(b)?)
        }
        other => return Err(format!("unsupported video codec {}", String::from_utf8_lossy(other))),
    };
    Ok(Init { codec, timescale, nal_len, param_sets, width, height })
}

/// Samples of one media segment (moof + mdat pairs), borrowing `buf`.
pub fn parse_segment(buf: &[u8]) -> Result<Vec<Sample<'_>>, String> {
    let mut out = Vec::new();
    for (kind, moof, moof_start) in boxes(buf) {
        if &kind != b"moof" {
            continue;
        }
        for (k, traf, _) in boxes(moof) {
            if &k != b"traf" {
                continue;
            }
            let mut default_duration = 0;
            let mut default_size = 0;
            let mut default_flags = 0;
            let mut base: Option<usize> = None;
            let mut dts: u64 = 0;
            for (k2, b, _) in boxes(traf) {
                match &k2 {
                    b"tfhd" => {
                        need(b, 8, "tfhd")?;
                        let flags = u32be(b) & 0xff_ffff;
                        let mut p = 8; // version/flags + track_ID
                        if flags & 0x1 != 0 {
                            need(b, p + 8, "tfhd")?;
                            base = Some(u64be(&b[p..]) as usize);
                            p += 8;
                        }
                        if flags & 0x2 != 0 {
                            p += 4;
                        }
                        if flags & 0x8 != 0 {
                            need(b, p + 4, "tfhd")?;
                            default_duration = u32be(&b[p..]);
                            p += 4;
                        }
                        if flags & 0x10 != 0 {
                            need(b, p + 4, "tfhd")?;
                            default_size = u32be(&b[p..]);
                            p += 4;
                        }
                        if flags & 0x20 != 0 {
                            need(b, p + 4, "tfhd")?;
                            default_flags = u32be(&b[p..]);
                        }
                    }
                    b"tfdt" => {
                        need(b, 8, "tfdt")?;
                        dts = if b[0] == 1 {
                            need(b, 12, "tfdt")?;
                            u64be(&b[4..])
                        } else {
                            u32be(&b[4..]) as u64
                        };
                    }
                    _ => {}
                }
            }
            // Without base-data-offset, offsets are relative to the moof.
            let base = base.unwrap_or(moof_start);
            for (k2, b, _) in boxes(traf) {
                if &k2 != b"trun" {
                    continue;
                }
                need(b, 8, "trun")?;
                let version = b[0];
                let flags = u32be(b) & 0xff_ffff;
                let count = u32be(&b[4..]) as usize;
                let mut p = 8;
                let mut data = base;
                if flags & 0x1 != 0 {
                    need(b, p + 4, "trun")?;
                    data = (base as i64 + u32be(&b[p..]) as i32 as i64) as usize;
                    p += 4;
                }
                let mut first_flags = None;
                if flags & 0x4 != 0 {
                    need(b, p + 4, "trun")?;
                    first_flags = Some(u32be(&b[p..]));
                    p += 4;
                }
                for i in 0..count {
                    let mut dur = default_duration;
                    let mut size = default_size;
                    let mut sflags = if i == 0 { first_flags.unwrap_or(default_flags) } else { default_flags };
                    let mut cto = 0i64;
                    if flags & 0x100 != 0 {
                        need(b, p + 4, "trun entry")?;
                        dur = u32be(&b[p..]);
                        p += 4;
                    }
                    if flags & 0x200 != 0 {
                        need(b, p + 4, "trun entry")?;
                        size = u32be(&b[p..]);
                        p += 4;
                    }
                    if flags & 0x400 != 0 {
                        need(b, p + 4, "trun entry")?;
                        sflags = u32be(&b[p..]);
                        p += 4;
                    }
                    if flags & 0x800 != 0 {
                        need(b, p + 4, "trun entry")?;
                        let raw = u32be(&b[p..]);
                        cto = if version == 0 { raw as i64 } else { raw as i32 as i64 };
                        p += 4;
                    }
                    let end = data + size as usize;
                    if end > buf.len() {
                        return Err("sample past end of segment".into());
                    }
                    // sample_is_non_sync_sample is bit 16 of the sample flags.
                    let key = sflags & 0x1_0000 == 0;
                    out.push(Sample { dts, duration: dur, cto, key, data: &buf[data..end] });
                    dts += dur as u64;
                    data = end;
                }
            }
        }
    }
    Ok(out)
}

/// Length-prefixed NAL units → Annex B (00 00 00 01 start codes), with
/// `prefix` NAL units (parameter sets) in front.
pub fn to_annex_b(sample: &[u8], nal_len: usize, prefix: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sample.len() + 64 + prefix.iter().map(|p| p.len() + 4).sum::<usize>());
    for ps in prefix {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(ps);
    }
    let mut p = 0;
    while p + nal_len <= sample.len() {
        let mut len = 0usize;
        for i in 0..nal_len {
            len = (len << 8) | sample[p + i] as usize;
        }
        p += nal_len;
        if p + len > sample.len() {
            break;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&sample[p..p + len]);
        p += len;
    }
    out
}

fn to_ns(t: i64, timescale: u32) -> Ns {
    (t as i128 * SECOND as i128 / timescale as i128) as Ns
}

/// The access units of one media segment, Annex B, with the parameter sets
/// in front of the first one so that every segment decodes on its own (a
/// quality switch is just the next segment from another variant).
pub fn video_units(init: &Init, segment: &[u8]) -> Result<Vec<Unit>, String> {
    let samples = parse_segment(segment)?;
    Ok(samples
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let prefix: &[Vec<u8>] = if i == 0 { &init.param_sets } else { &[] };
            let dts = to_ns(s.dts as i64, init.timescale);
            Unit {
                codec: init.codec,
                pts: to_ns(s.dts as i64 + s.cto, init.timescale),
                dts,
                duration: to_ns(s.duration as i64, init.timescale),
                key: s.key,
                data: to_annex_b(s.data, init.nal_len, prefix),
            }
        })
        .collect())
}

#[cfg(test)]
pub(crate) mod build {
    //! Minimal fMP4 writers for tests.

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
        let mut b = vec![version];
        b.extend_from_slice(&flags.to_be_bytes()[1..]);
        b.extend_from_slice(body);
        bx(kind, &b)
    }

    /// An HEVC init segment with one VPS, SPS and PPS.
    pub fn init_hevc(timescale: u32, width: u16, height: u16, sets: &[&[u8]]) -> Vec<u8> {
        let mut mdhd = vec![0u8; 8];
        mdhd.extend_from_slice(&timescale.to_be_bytes());
        mdhd.extend_from_slice(&[0u8; 8]);
        let mdhd = full(b"mdhd", 0, 0, &mdhd);
        let mut hvcc = vec![0u8; 21];
        hvcc.push(0x03); // lengthSizeMinusOne = 3
        hvcc.push(sets.len() as u8);
        for (i, s) in sets.iter().enumerate() {
            hvcc.push(32 + i as u8);
            hvcc.extend_from_slice(&1u16.to_be_bytes());
            hvcc.extend_from_slice(&(s.len() as u16).to_be_bytes());
            hvcc.extend_from_slice(s);
        }
        let mut entry = vec![0u8; 78];
        entry[24..26].copy_from_slice(&width.to_be_bytes());
        entry[26..28].copy_from_slice(&height.to_be_bytes());
        entry.extend_from_slice(&bx(b"hvcC", &hvcc));
        let mut stsd = vec![0u8; 4];
        stsd.extend_from_slice(&1u32.to_be_bytes());
        stsd.extend_from_slice(&bx(b"hvc1", &entry));
        let stsd = full(b"stsd", 0, 0, &stsd[4..]);
        let stbl = bx(b"stbl", &stsd);
        let minf = bx(b"minf", &stbl);
        let mut mdia = mdhd;
        mdia.extend_from_slice(&minf);
        let trak = bx(b"trak", &bx(b"mdia", &mdia));
        let mut out = bx(b"ftyp", b"iso6\0\0\0\0");
        out.extend_from_slice(&bx(b"moov", &trak));
        out
    }

    /// A media segment: samples (duration, cto, key, payload NALs).
    pub fn segment(dts: u64, samples: &[(u32, i32, bool, Vec<u8>)]) -> Vec<u8> {
        let tfhd = full(b"tfhd", 0, 0x02_0000, &1u32.to_be_bytes());
        let tfdt = full(b"tfdt", 1, 0, &dts.to_be_bytes());
        let mut mdat_body = Vec::new();
        let mut entries = Vec::new();
        for (dur, cto, key, nal) in samples {
            let mut s = (nal.len() as u32).to_be_bytes().to_vec();
            s.extend_from_slice(nal);
            entries.extend_from_slice(&dur.to_be_bytes());
            entries.extend_from_slice(&(s.len() as u32).to_be_bytes());
            entries.extend_from_slice(&(if *key { 0x0200_0000u32 } else { 0x0101_0000 }).to_be_bytes());
            entries.extend_from_slice(&cto.to_be_bytes());
            mdat_body.extend_from_slice(&s);
        }
        let trun_len = 20 + entries.len();
        let traf_len = 8 + tfhd.len() + tfdt.len() + trun_len;
        let moof_len = 8 + 16 + traf_len;
        let mut trun = (samples.len() as u32).to_be_bytes().to_vec();
        trun.extend_from_slice(&((moof_len + 8) as u32).to_be_bytes());
        trun.extend_from_slice(&entries);
        let trun = full(b"trun", 1, 0xf01, &trun);
        let mut traf = tfhd;
        traf.extend_from_slice(&tfdt);
        traf.extend_from_slice(&trun);
        let mut moof = full(b"mfhd", 0, 0, &1u32.to_be_bytes());
        moof.extend_from_slice(&bx(b"traf", &traf));
        let mut out = bx(b"moof", &moof);
        assert_eq!(out.len(), moof_len);
        out.extend_from_slice(&bx(b"mdat", &mdat_body));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_and_segment_round_trip() {
        let init = parse_init(&build::init_hevc(90_000, 1920, 1008, &[b"vps", b"sps", b"pps"])).unwrap();
        assert_eq!(init.codec, Codec::H265);
        assert_eq!((init.width, init.height, init.timescale, init.nal_len), (1920, 1008, 90_000, 4));
        assert_eq!(init.param_sets, vec![b"vps".to_vec(), b"sps".to_vec(), b"pps".to_vec()]);

        let seg = build::segment(900_000, &[(3754, 7508, true, vec![0x26, 1]), (3754, -3754, false, vec![0x02, 2])]);
        let units = video_units(&init, &seg).unwrap();
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].dts, 10 * SECOND);
        assert_eq!(units[0].pts, units[0].dts + to_ns(7508, 90_000));
        assert!(units[0].key && !units[1].key);
        assert_eq!(units[1].dts, 10 * SECOND + to_ns(3754, 90_000));
        assert_eq!(units[1].pts, 10 * SECOND);
        // Parameter sets only in front of the first unit.
        assert_eq!(&units[0].data[..7], &[0, 0, 0, 1, b'v', b'p', b's']);
        assert_eq!(units[1].data, vec![0, 0, 0, 1, 0x02, 2]);
    }

    #[test]
    fn rejects_truncated_input() {
        let init = build::init_hevc(90_000, 1280, 720, &[b"v", b"s", b"p"]);
        assert!(parse_init(&init[..init.len() - 5]).is_err());
        let seg = build::segment(0, &[(3754, 0, true, vec![1, 2, 3])]);
        assert!(parse_segment(&seg[..seg.len() - 2]).is_err());
    }
}
