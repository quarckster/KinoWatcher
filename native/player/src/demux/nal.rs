//! What an Annex B access unit's NAL headers say about decoding it: whether
//! any other picture needs it, so frames before a seek target that nobody
//! references can be left out (the decoder only has to reach the target).

use crate::media::Codec;

/// NAL units of an Annex B access unit (without start codes).
fn nals(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            // The next start code, without the zero byte of a 4-byte one.
            let e = s - 3;
            if e > 0 && data[e - 1] == 0 {
                e - 1
            } else {
                e
            }
        })
        .chain(std::iter::once(data.len()))
        .collect();
    starts.into_iter().zip(ends).filter(|(s, e)| e > s).map(move |(s, e)| &data[s..e])
}

/// From an access unit carrying an HEVC SPS: whether the stream has a
/// single temporal sub-layer (then a sub-layer non-reference picture is
/// referenced by nothing).
pub fn hevc_single_layer(data: &[u8]) -> Option<bool> {
    nals(data).find(|n| n.len() >= 3 && (n[0] >> 1) & 0x3f == 33).map(|sps| (sps[2] >> 1) & 7 == 0)
}

/// Whether no other picture references this one. HEVC only counts when
/// `single_layer` (see `hevc_single_layer`). False when unsure.
pub fn unreferenced(codec: Codec, data: &[u8], single_layer: bool) -> bool {
    match codec {
        Codec::H265 => {
            single_layer
                && nals(data).find(|n| n.len() >= 2 && (n[0] >> 1) & 0x3f < 32).map(|n| (n[0] >> 1) & 0x3f).map(|t| t <= 14 && t % 2 == 0).unwrap_or(false)
        }
        Codec::H264 => nals(data).find(|n| !n.is_empty() && matches!(n[0] & 0x1f, 1 | 5)).map(|n| n[0] & 0x60 == 0).unwrap_or(false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn au(nals: &[&[u8]]) -> Vec<u8> {
        nals.iter().flat_map(|n| [&[0u8, 0, 0, 1][..], n].concat()).collect()
    }

    #[test]
    fn hevc() {
        // SPS with sps_max_sub_layers_minus1 = 0, then 2.
        let sps1: &[u8] = &[0x42, 0x01, 0x01, 0x01];
        let sps3: &[u8] = &[0x42, 0x01, 0x05, 0x01];
        let idr = au(&[&[0x40, 0x01, 0xc], sps1, &[0x26, 0x01, 0xaf]]);
        assert_eq!(hevc_single_layer(&idr), Some(true));
        assert_eq!(hevc_single_layer(&au(&[sps3])), Some(false));
        assert_eq!(hevc_single_layer(&au(&[&[0x02, 0x01, 0x80]])), None);
        // TRAIL_N (0) after an AUD, TRAIL_R (1), IDR.
        let trail_n = au(&[&[0x46, 0x01, 0x50], &[0x00, 0x01, 0x80]]);
        let trail_r = au(&[&[0x02, 0x01, 0x80]]);
        assert!(unreferenced(Codec::H265, &trail_n, true));
        assert!(!unreferenced(Codec::H265, &trail_n, false));
        assert!(!unreferenced(Codec::H265, &trail_r, true));
        assert!(!unreferenced(Codec::H265, &idr, true));
    }

    #[test]
    fn h264() {
        let b = au(&[&[0x09, 0xf0], &[0x01, 0x9e]]); // nal_ref_idc 0, non-IDR slice
        let p = au(&[&[0x41, 0x9a]]); // nal_ref_idc 2
        assert!(unreferenced(Codec::H264, &b, false));
        assert!(!unreferenced(Codec::H264, &p, false));
    }

    #[test]
    fn three_byte_start_codes() {
        let d = [0, 0, 1, 0x00, 0x01, 0x80, 0, 0, 1, 0x02, 0x01];
        assert_eq!(nals(&d).count(), 2);
        assert!(unreferenced(Codec::H265, &d, true));
    }
}
