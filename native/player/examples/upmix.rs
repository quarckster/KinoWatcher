//! upmix <in.aac> <out.aac>: lay a stereo ADTS stream out as 5.1 (aac.rs),
//! for checking against a decoder.

#[cfg(target_arch = "arm")]
#[path = "../../ndl-probe/src/compat.rs"]
mod compat;

fn main() {
    #[cfg(target_arch = "arm")]
    let _ = compat::getauxval(16);
    let a: Vec<String> = std::env::args().collect();
    let d = std::fs::read(&a[1]).expect("read");
    let t = std::time::Instant::now();
    let (mut out, mut p, mut done, mut kept) = (Vec::new(), 0, 0, 0);
    while p + 7 <= d.len() {
        let len = (((d[p + 3] & 3) as usize) << 11) | ((d[p + 4] as usize) << 3) | ((d[p + 5] as usize) >> 5);
        let f = &d[p..(p + len).min(d.len())];
        match player::aac::stereo_as_51(f) {
            Some(g) => {
                out.extend(g);
                done += 1
            }
            None => {
                out.extend(f);
                kept += 1
            }
        }
        p += len.max(1);
    }
    let took = t.elapsed();
    std::fs::write(&a[2], out).expect("write");
    eprintln!("{done} frames laid out as 5.1, {kept} kept, in {took:?}");
}
