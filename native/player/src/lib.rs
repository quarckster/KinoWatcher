//! KinoWatcher's native HLS player core: playlists, fetching, demuxing and
//! adaptive bitrate, independent of the TV's media pipeline (see
//! native/DESIGN.md).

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
