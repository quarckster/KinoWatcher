// Just enough fragmented-MP4 parsing for kino.watch HLS4 video: the init
// segment (timescale, HEVC/H.264 parameter sets) and media segments
// (moof/trun sample sizes and durations, mdat data), turned into Annex B
// access units for a hardware decoder.

pub struct Init {
    pub timescale: u32,
    pub codec: [u8; 4],
    /// NAL length size in samples (usually 4).
    pub nal_len: usize,
    /// VPS/SPS/PPS (HEVC) or SPS/PPS (H.264), each without start code.
    pub param_sets: Vec<Vec<u8>>,
    pub width: u16,
    pub height: u16,
}

pub struct Sample {
    pub duration: u32,
    pub data: Vec<u8>, // length-prefixed NAL units
}

fn u16be(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn u32be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Iterate boxes in `buf`: (type, body, absolute offset of the box start).
fn boxes(buf: &[u8]) -> Vec<([u8; 4], &[u8], usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= buf.len() {
        let mut size = u32be(&buf[i..]) as usize;
        let kind = [buf[i + 4], buf[i + 5], buf[i + 6], buf[i + 7]];
        let mut hdr = 8;
        if size == 1 && i + 16 <= buf.len() {
            size = u64::from_be_bytes(buf[i + 8..i + 16].try_into().unwrap()) as usize;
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
    for (n, want) in path.iter().enumerate() {
        let (_, body, _) = boxes(cur).into_iter().find(|(k, _, _)| k == *want)?;
        cur = body;
        // Sample entries have fixed fields before their child boxes.
        if n + 1 < path.len() && (*want == b"stsd") {
            cur = &cur[8..];
        }
    }
    Some(cur)
}

pub fn parse_init(buf: &[u8]) -> Result<Init, String> {
    let mdhd = find(buf, &[b"moov", b"trak", b"mdia", b"mdhd"]).ok_or("no mdhd")?;
    let timescale = if mdhd[0] == 1 { u32be(&mdhd[20..]) } else { u32be(&mdhd[12..]) };
    let stsd = find(buf, &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"]).ok_or("no stsd")?;
    let (codec, entry, _) = boxes(&stsd[8..]).into_iter().next().ok_or("empty stsd")?;
    // VisualSampleEntry: 78 bytes of fields, then child boxes.
    let width = u16be(&entry[24..]);
    let height = u16be(&entry[26..]);
    let children = boxes(&entry[78..]);
    let mut param_sets = Vec::new();
    let nal_len;
    if let Some((_, hvcc, _)) = children.iter().find(|(k, _, _)| k == b"hvcC") {
        nal_len = (hvcc[21] & 3) as usize + 1;
        let arrays = hvcc[22] as usize;
        let mut p = 23;
        for _ in 0..arrays {
            let count = u16be(&hvcc[p + 1..]) as usize;
            p += 3;
            for _ in 0..count {
                let len = u16be(&hvcc[p..]) as usize;
                param_sets.push(hvcc[p + 2..p + 2 + len].to_vec());
                p += 2 + len;
            }
        }
    } else if let Some((_, avcc, _)) = children.iter().find(|(k, _, _)| k == b"avcC") {
        nal_len = (avcc[4] & 3) as usize + 1;
        let mut p = 5;
        let sps = (avcc[p] & 0x1f) as usize;
        p += 1;
        for _ in 0..sps {
            let len = u16be(&avcc[p..]) as usize;
            param_sets.push(avcc[p + 2..p + 2 + len].to_vec());
            p += 2 + len;
        }
        let pps = avcc[p] as usize;
        p += 1;
        for _ in 0..pps {
            let len = u16be(&avcc[p..]) as usize;
            param_sets.push(avcc[p + 2..p + 2 + len].to_vec());
            p += 2 + len;
        }
    } else {
        return Err(format!("no hvcC/avcC in {}", String::from_utf8_lossy(&codec)));
    }
    Ok(Init { timescale, codec, nal_len, param_sets, width, height })
}

/// Samples of one media segment (moof + mdat pairs).
pub fn parse_segment(buf: &[u8]) -> Result<Vec<Sample>, String> {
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
            for (k2, b, _) in boxes(traf) {
                if &k2 == b"tfhd" {
                    let flags = u32be(b) & 0xff_ffff;
                    let mut p = 8; // version/flags + track_ID
                    if flags & 0x1 != 0 { p += 8; }
                    if flags & 0x2 != 0 { p += 4; }
                    if flags & 0x8 != 0 { default_duration = u32be(&b[p..]); p += 4; }
                    if flags & 0x10 != 0 { default_size = u32be(&b[p..]); }
                }
            }
            for (k2, b, _) in boxes(traf) {
                if &k2 != b"trun" {
                    continue;
                }
                let flags = u32be(b) & 0xff_ffff;
                let count = u32be(&b[4..]) as usize;
                let mut p = 8;
                let mut data = moof_start;
                if flags & 0x1 != 0 {
                    data = (moof_start as i64 + u32be(&b[p..]) as i32 as i64) as usize;
                    p += 4;
                }
                if flags & 0x4 != 0 { p += 4; }
                for _ in 0..count {
                    let mut dur = default_duration;
                    let mut size = default_size;
                    if flags & 0x100 != 0 { dur = u32be(&b[p..]); p += 4; }
                    if flags & 0x200 != 0 { size = u32be(&b[p..]); p += 4; }
                    if flags & 0x400 != 0 { p += 4; }
                    if flags & 0x800 != 0 { p += 4; }
                    let end = data + size as usize;
                    if end > buf.len() {
                        return Err("sample past end of segment".into());
                    }
                    out.push(Sample { duration: dur, data: buf[data..end].to_vec() });
                    data = end;
                }
            }
        }
    }
    Ok(out)
}

/// Length-prefixed NAL units → Annex B (00 00 00 01 start codes).
pub fn to_annex_b(sample: &[u8], nal_len: usize, prefix: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sample.len() + 64);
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
