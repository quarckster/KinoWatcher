//! KinoWatcher's native HLS player core: playlists, fetching, demuxing and
//! adaptive bitrate, independent of the TV's media pipeline (see
//! native/DESIGN.md).

/// Seconds since the first log line (to time the debug log).
pub fn uptime() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// A debug log line on stderr, with the time.
macro_rules! dlog {
    ($($a:tt)*) => { eprintln!("{:9.3} {}", $crate::uptime(), format!($($a)*)) };
}

pub mod aac;
pub mod abr;
pub mod demux;
pub mod engine;
pub mod fetch;
pub mod hls;
#[cfg(target_arch = "arm")]
pub mod luna;
pub mod media;
pub mod sink;
#[cfg(target_arch = "arm")]
pub mod smp;
#[cfg(test)]
mod testing;
