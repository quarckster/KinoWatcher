//! HTTP(S) downloads with progress: time to first byte and bytes as they
//! arrive feed the bandwidth estimate, and the progress callback can cancel
//! a download (a seek, or abandoning a segment that would arrive too late).

use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ureq::{Agent, ResponseExt};

use crate::hls::ByteRange;

#[derive(Clone, Debug, PartialEq)]
pub enum FetchError {
    /// 403/404/410: kino.watch's signed links have expired.
    Expired(u16),
    Status(u16),
    Network(String),
    Cancelled,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Expired(s) => write!(f, "link expired (HTTP {})", s),
            FetchError::Status(s) => write!(f, "HTTP {}", s),
            FetchError::Network(e) => write!(f, "network: {}", e),
            FetchError::Cancelled => write!(f, "cancelled"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub bytes: u64,
    /// Content-Length, when the server sent one.
    pub total: Option<u64>,
    /// Request start to response headers.
    pub ttfb: Duration,
    /// Since the response headers.
    pub transfer: Duration,
}

#[derive(Debug)]
pub struct Fetched {
    pub data: Vec<u8>,
    /// The URL after redirects (base for relative URIs).
    pub url: String,
    pub ttfb: Duration,
    pub transfer: Duration,
}

pub struct Fetcher {
    agent: Agent,
}

impl Default for Fetcher {
    fn default() -> Self {
        Self::new()
    }
}

const CHUNK: usize = 64 * 1024;

/// A cap on all downloads together, bits per second (0: none): for trying
/// the ABR on a slow network (the service's debug mode sets it).
pub static RATE_LIMIT: AtomicU64 = AtomicU64::new(0);
/// When the capped link is free again.
static LINK_FREE: Mutex<Option<Instant>> = Mutex::new(None);

/// Wait as long as `bytes` take at the capped rate, shared by all downloads.
fn throttle(bytes: usize) {
    let rate = RATE_LIMIT.load(Ordering::Relaxed);
    if rate == 0 {
        return;
    }
    let now = Instant::now();
    let until = {
        let mut free = LINK_FREE.lock().unwrap();
        let start = free.filter(|f| *f > now).unwrap_or(now);
        let until = start + Duration::from_secs_f64(bytes as f64 * 8.0 / rate as f64);
        *free = Some(until);
        until
    };
    std::thread::sleep(until.saturating_duration_since(now));
}

impl Fetcher {
    pub fn new() -> Self {
        let config = Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            // A body that stops arriving; a slow one is the ABR's business.
            .timeout_per_read(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .user_agent("KinoWatcher")
            .max_idle_connections_per_host(4)
            .build();
        Fetcher { agent: config.into() }
    }

    /// GET `url` (or a byte range of it). `progress` is called after each
    /// chunk; returning false cancels the download.
    pub fn get(&self, url: &str, range: Option<&ByteRange>, mut progress: impl FnMut(&Progress) -> bool) -> Result<Fetched, FetchError> {
        let start = Instant::now();
        let mut req = self.agent.get(url);
        if let Some(r) = range {
            req = req.header("Range", &format!("bytes={}-{}", r.offset, r.offset + r.length.max(1) - 1));
        }
        let resp = req.call().map_err(|e| FetchError::Network(e.to_string()))?;
        let ttfb = start.elapsed();
        let status = resp.status().as_u16();
        match status {
            200..=299 => {}
            403 | 404 | 410 => return Err(FetchError::Expired(status)),
            _ => return Err(FetchError::Status(status)),
        }
        let final_url = resp.get_uri().to_string();
        let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        let mut reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
        let mut data = Vec::with_capacity(total.unwrap_or(256 * 1024).min(64 << 20) as usize);
        let body_start = Instant::now();
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = reader.read(&mut buf).map_err(|e| FetchError::Network(e.to_string()))?;
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            throttle(n);
            let p = Progress { bytes: data.len() as u64, total, ttfb, transfer: body_start.elapsed() };
            if !progress(&p) {
                return Err(FetchError::Cancelled);
            }
        }
        if let Some(t) = total {
            if (data.len() as u64) < t {
                return Err(FetchError::Network(format!("short body: {} of {} bytes", data.len(), t)));
            }
        }
        Ok(Fetched { data, url: final_url, ttfb, transfer: body_start.elapsed() })
    }

    /// A playlist as text, with its final URL.
    pub fn get_text(&self, url: &str) -> Result<(String, String), FetchError> {
        let f = self.get(url, None, |_| true)?;
        Ok((String::from_utf8_lossy(&f.data).into_owned(), f.url))
    }
}
