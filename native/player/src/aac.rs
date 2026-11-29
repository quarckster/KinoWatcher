//! Stereo AAC-LC frames laid out as 5.1, without decoding them.
//!
//! LG's AAC decoder resets when the channel count changes, so switching a
//! 5.1 dub for a stereo one (both common on kino.watch) leaves a gap of
//! silence. Given as 5.1 instead, a stereo frame keeps the decoder as it
//! was: its channel pair element is copied bit for bit to the front
//! left/right, and silent centre, surround and LFE channels are added (an
//! element with no scale factor bands: a few bytes each).

/// Bits written most significant first.
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn with_capacity(bytes: usize) -> BitWriter {
        BitWriter { out: Vec::with_capacity(bytes), acc: 0, n: 0 }
    }

    /// The low `bits` (at most 32) of `v`.
    fn put(&mut self, v: u32, bits: u32) {
        self.acc = (self.acc << bits) | (v as u64 & ((1u64 << bits) - 1));
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
        self.acc &= (1u64 << self.n) - 1;
    }

    /// The first `bits` bits of `src`.
    fn copy(&mut self, src: &[u8], bits: usize) {
        for &b in &src[..bits / 8] {
            self.put(b as u32, 8);
        }
        let rest = (bits % 8) as u32;
        if rest > 0 {
            self.put((src[bits / 8] >> (8 - rest)) as u32, rest);
        }
    }

    /// Padded with zero bits to a whole byte.
    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push((self.acc << (8 - self.n)) as u8);
        }
        self.out
    }
}

const ID_SCE: u32 = 0;
const ID_CPE: u32 = 1;
const ID_LFE: u32 = 3;
const ID_END: u32 = 7;

/// A silent individual_channel_stream (no common window): global gain, a
/// long window with no scale factor bands, no pulse, TNS or gain control.
fn silent_ics(w: &mut BitWriter) {
    w.put(100, 8); // global_gain (unused: no bands)
    w.put(0, 1); // ics_reserved_bit
    w.put(0, 2); // window_sequence: ONLY_LONG_SEQUENCE
    w.put(0, 1); // window_shape: sine
    w.put(0, 6); // max_sfb
    w.put(0, 1); // predictor_data_present
    w.put(0, 3); // pulse, tns, gain control data present
}

fn bit(b: &[u8], i: usize) -> u8 {
    (b[i / 8] >> (7 - i % 8)) & 1
}

/// An ADTS frame's channel count (0 if it isn't ADTS).
pub fn channels(f: &[u8]) -> u32 {
    if f.len() < 7 || f[0] != 0xff || f[1] & 0xf6 != 0xf0 {
        return 0;
    }
    (((f[2] & 1) as u32) << 2) | (f[3] >> 6) as u32
}

/// `f`, a stereo AAC-LC ADTS frame, as a 5.1 one; None for frames this
/// can't lay out (another profile or channel count, CRC, several raw
/// blocks, or anything but a single channel pair before the end).
pub fn stereo_as_51(f: &[u8]) -> Option<Vec<u8>> {
    if channels(f) != 2 || f[1] & 1 == 0 || f[2] >> 6 != 1 || f[6] & 3 != 0 {
        return None;
    }
    let len = (((f[3] & 3) as usize) << 11) | ((f[4] as usize) << 3) | ((f[5] as usize) >> 5);
    if len <= 8 || len > f.len() {
        return None;
    }
    let pay = &f[7..len];
    if (pay[0] >> 5) as u32 != ID_CPE {
        return None;
    }
    // The raw data block ends with ID_END and zero bits to the byte: the
    // last set bit closes it.
    let last = pay.iter().rposition(|&b| b != 0)?;
    let end = last * 8 + 8 - pay[last].trailing_zeros() as usize;
    if end < 3 + 8 || (1..=3).any(|i| bit(pay, end - i) != 1) {
        return None;
    }
    let content = end - 3;
    let tag = ((pay[0] >> 1) & 0xf) as u32;

    let mut w = BitWriter::with_capacity(len + 16);
    // Header: 5.1 (channel configuration 6), the new length, VBR fullness.
    w.copy(&f[..2], 16);
    w.put((f[2] & 0xfe) as u32 | 1, 8);
    w.put((f[3] & 0x3c) as u32 | 0x80, 8);
    w.put(0, 24); // length and fullness, set below
    // Centre, the original front pair, the surround pair, LFE.
    w.put(ID_SCE, 3);
    w.put(0, 4);
    silent_ics(&mut w);
    w.copy(pay, content);
    w.put(ID_CPE, 3);
    w.put((tag + 1) & 0xf, 4);
    w.put(0, 1); // common_window
    silent_ics(&mut w);
    silent_ics(&mut w);
    w.put(ID_LFE, 3);
    w.put(0, 4);
    silent_ics(&mut w);
    w.put(ID_END, 3);
    let mut out = w.finish();

    let n = out.len();
    if n >= 1 << 13 {
        return None;
    }
    const FULLNESS: usize = 0x7ff;
    out[3] = (out[3] & 0xfc) | (n >> 11) as u8;
    out[4] = (n >> 3) as u8;
    out[5] = ((n & 7) << 5) as u8 | (FULLNESS >> 6) as u8;
    out[6] = ((FULLNESS & 0x3f) << 2) as u8; // one raw data block
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ADTS header for AAC LC 48 kHz with `ch` channels and `len` bytes.
    fn header(ch: u8, len: usize) -> Vec<u8> {
        vec![0xff, 0xf1, 0x4c | (ch >> 2), ((ch & 3) << 6) | (len >> 11) as u8, (len >> 3) as u8, ((len & 7) << 5) as u8 | 0x1f, 0xfc]
    }

    /// A stereo frame whose payload is a CPE (tag 0) of `body` bits, END and padding.
    fn stereo(body: &[u8], body_bits: usize) -> Vec<u8> {
        let mut w = BitWriter::with_capacity(64);
        w.put(ID_CPE, 3);
        w.put(0, 4);
        w.copy(body, body_bits);
        w.put(ID_END, 3);
        let pay = w.finish();
        let mut f = header(2, 7 + pay.len());
        f.extend(pay);
        f
    }

    fn bits(b: &[u8], from: usize, n: usize) -> u32 {
        (from..from + n).fold(0, |v, i| v << 1 | bit(b, i) as u32)
    }

    #[test]
    fn lays_a_stereo_frame_out_as_51() {
        let body = [0xa5, 0x3c, 0xff, 0x01, 0x80];
        let f = stereo(&body, 37);
        let g = stereo_as_51(&f).unwrap();
        assert_eq!(channels(&g), 6);
        assert_eq!(&g[..3], &[0xff, 0xf1, 0x4d]);
        let len = ((g[3] as usize & 3) << 11) | (g[4] as usize) << 3 | g[5] as usize >> 5;
        assert_eq!(len, g.len());
        assert_eq!(g[6] & 3, 0);
        let p = &g[7..];
        // Silent SCE: id, tag, 22 bits of stream.
        assert_eq!(bits(p, 0, 3), ID_SCE);
        assert_eq!(bits(p, 7, 8), 100);
        assert_eq!(bits(p, 15, 14), 0);
        // The original CPE, bit for bit.
        assert_eq!(bits(p, 29, 7), ID_CPE << 4);
        for i in 0..37 {
            assert_eq!(bit(p, 36 + i), bit(&body, i), "bit {i}");
        }
        // Silent CPE (tag 1), LFE, END, zero padding.
        let mut at = 36 + 37;
        assert_eq!(bits(p, at, 8), (ID_CPE << 5) | (1 << 1));
        at += 8 + 22 * 2;
        assert_eq!(bits(p, at, 7), ID_LFE << 4);
        at += 7 + 22;
        assert_eq!(bits(p, at, 3), ID_END);
        at += 3;
        assert_eq!(p.len(), at.div_ceil(8));
        assert!((at..p.len() * 8).all(|i| bit(p, i) == 0));
    }

    #[test]
    fn leaves_other_frames_alone() {
        let f = stereo(&[0x12, 0x34], 16);
        // 5.1 already, mono.
        let mut g = f.clone();
        g[2] |= 1;
        g[3] = (g[3] & 0x3f) | 0x80;
        assert_eq!(stereo_as_51(&g), None);
        let mut g = f.clone();
        g[3] = (g[3] & 0x3f) | 0x40;
        assert_eq!(stereo_as_51(&g), None);
        // CRC, HE-AAC's object type, several raw blocks.
        let mut g = f.clone();
        g[1] &= 0xfe;
        assert_eq!(stereo_as_51(&g), None);
        let mut g = f.clone();
        g[2] &= 0x3f;
        assert_eq!(stereo_as_51(&g), None);
        let mut g = f.clone();
        g[6] |= 1;
        assert_eq!(stereo_as_51(&g), None);
        // Not starting with a channel pair; no END.
        let mut g = f.clone();
        g[7] &= 0x1f;
        assert_eq!(stereo_as_51(&g), None);
        let mut g = f.clone();
        let n = g.len();
        g[n - 1] = 0;
        g[n - 2] = 0;
        assert_eq!(stereo_as_51(&g), None);
        assert!(stereo_as_51(&f).is_some());
    }
}
