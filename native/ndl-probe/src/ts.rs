// Minimal MPEG-TS demuxing for kino.watch HLS4 audio segments: collect the
// PES payloads of the first audio stream and split them into ADTS frames.

/// ADTS frames (header included) of the first audio PES stream in `buf`.
pub fn adts_frames(buf: &[u8]) -> Vec<Vec<u8>> {
    let mut audio_pid: Option<u16> = None;
    let mut pes: Vec<u8> = Vec::new();
    let mut payloads: Vec<Vec<u8>> = Vec::new();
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
        if pusi && data.len() > 3 && data[0] == 0 && data[1] == 0 && data[2] == 1 {
            let stream_id = data[3];
            if audio_pid.is_none() && (0xc0..=0xdf).contains(&stream_id) {
                audio_pid = Some(pid);
            }
            if Some(pid) == audio_pid {
                if !pes.is_empty() {
                    payloads.push(std::mem::take(&mut pes));
                }
                let hdr_len = 9 + data[8] as usize;
                pes.extend_from_slice(&data[hdr_len.min(data.len())..]);
            }
        } else if Some(pid) == audio_pid {
            pes.extend_from_slice(data);
        }
    }
    if !pes.is_empty() {
        payloads.push(pes);
    }

    let mut frames = Vec::new();
    for pl in payloads {
        let mut i = 0;
        while i + 7 <= pl.len() {
            if pl[i] != 0xff || pl[i + 1] & 0xf0 != 0xf0 {
                i += 1;
                continue;
            }
            let len = (((pl[i + 3] & 3) as usize) << 11) | ((pl[i + 4] as usize) << 3) | ((pl[i + 5] as usize) >> 5);
            if len < 7 || i + len > pl.len() {
                break;
            }
            frames.push(pl[i..i + len].to_vec());
            i += len;
        }
    }
    frames
}

/// (sample rate, channels) from an ADTS header.
pub fn adts_info(frame: &[u8]) -> (u32, u32) {
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let idx = ((frame[2] >> 2) & 0xf) as usize;
    let ch = (((frame[2] & 1) as u32) << 2) | ((frame[3] >> 6) as u32);
    (RATES.get(idx).copied().unwrap_or(0), ch)
}

/// PES payloads of the first video stream (stream id 0xE0–0xEF), each with
/// its PTS in 90 kHz units: for H.264/HEVC in TS one PES is one access unit,
/// already in Annex B form.
pub fn video_units(buf: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut pid_sel: Option<u16> = None;
    let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut cur: Option<(u64, Vec<u8>)> = None;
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
        if pusi && data.len() > 13 && data[0] == 0 && data[1] == 0 && data[2] == 1 && (0xe0..=0xef).contains(&data[3]) {
            if pid_sel.is_none() {
                pid_sel = Some(pid);
            }
            if Some(pid) != pid_sel {
                continue;
            }
            if let Some(u) = cur.take() {
                out.push(u);
            }
            let pts = if data[7] & 0x80 != 0 {
                (((data[9] >> 1) & 0x07) as u64) << 30
                    | (data[10] as u64) << 22
                    | ((data[11] >> 1) as u64) << 15
                    | (data[12] as u64) << 7
                    | (data[13] >> 1) as u64
            } else {
                out.last().map(|u| u.0).unwrap_or(0)
            };
            let hdr = 9 + data[8] as usize;
            cur = Some((pts, data[hdr.min(data.len())..].to_vec()));
        } else if Some(pid) == pid_sel {
            if let Some(u) = cur.as_mut() {
                u.1.extend_from_slice(data);
            }
        }
    }
    if let Some(u) = cur {
        out.push(u);
    }
    out
}

/// PES payloads of the first audio stream (stream id 0xC0–0xDF or private
/// stream 1, 0xBD) with their PTS in 90 kHz units: whole packets, for codecs
/// we don't split into frames (e.g. AC3, whose frames start with 0x0B77).
#[allow(dead_code)]
pub fn audio_units(buf: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let mut pid_sel: Option<u16> = None;
    let mut out: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut cur: Option<(u64, Vec<u8>)> = None;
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
        let is_audio_pes = |d: &[u8]| d.len() > 13 && d[0] == 0 && d[1] == 0 && d[2] == 1 && ((0xc0..=0xdf).contains(&d[3]) || d[3] == 0xbd);
        if pusi && is_audio_pes(data) {
            if pid_sel.is_none() {
                pid_sel = Some(pid);
            }
            if Some(pid) != pid_sel {
                continue;
            }
            if let Some(u) = cur.take() {
                out.push(u);
            }
            let pts = if data[7] & 0x80 != 0 {
                (((data[9] >> 1) & 0x07) as u64) << 30
                    | (data[10] as u64) << 22
                    | ((data[11] >> 1) as u64) << 15
                    | (data[12] as u64) << 7
                    | (data[13] >> 1) as u64
            } else {
                out.last().map(|u| u.0).unwrap_or(0)
            };
            let hdr = 9 + data[8] as usize;
            cur = Some((pts, data[hdr.min(data.len())..].to_vec()));
        } else if Some(pid) == pid_sel {
            if let Some(u) = cur.as_mut() {
                u.1.extend_from_slice(data);
            }
        }
    }
    if let Some(u) = cur {
        out.push(u);
    }
    out
}
