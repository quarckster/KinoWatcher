# Native player (Rust)

KinoWatcher's own HLS player for webOS 4: one Rust binary that downloads
kino.watch streams and feeds them to LG's media pipeline, run as the Luna
service `com.kinowatcher.app.player` and controlled by the web app. hls.js
stays as the fallback.

- `player`: the player crate. `player-service` is the Luna service,
  `kwplay` a command-line player for development.
- `abr-sim`: a simulator that compares our adaptive bitrate with hls.js's
  on network traces (see its README).

## What we got

```
┌──────────────────── KinoWatcher IPK ─────────────────────────┐
│ Web app (TypeScript)           │ player-service (Rust)        │
│  catalog, login, settings      │  hls    playlists, variants  │
│  player screen, subtitles      │  fetch  HTTPS (rustls)       │
│  watch progress                │  abr    quality decisions    │
│                                │  demux  fMP4, MPEG-TS        │
│  service.ts ── Luna bus ──────►│  engine loader + feeder      │
│  hls.js (fallback)             │  smp    LG's media pipeline  │
└────────────────────────────────┴──────────────────────────────┘
```

- **The split.** The web app passes one signed master URL; the service never
  sees tokens or client credentials. The pipeline runs in the service's
  process and draws on the TV's video layer. While it plays, the page is
  transparent and draws only the controls and subtitles (WebVTT, fetched and
  timed by the web app).
- **Luna API.** `info`, `load {url, audio, startMs, quality, bandwidth,
  stereoAs51}`, `play`, `pause`, `stop`, `seek {ms}`, `setAudio {index}`,
  `setQuality {quality}`, `setWindow`, and `status` (subscribe: posted on
  every change, about four times a second while playing). Only
  `com.kinowatcher.app` may call it.
- **Lifecycle.** The bus starts the service on the first call. When the web
  app's `status` subscription goes away the service stops the pipeline; it
  exits after 30 s with nothing to do. The web app calls `stop` itself when
  it leaves the player.
- **Install.** `npm run package` builds the service into the app's IPK. The
  service runs in the app's jail, not as root. At launch the web app checks
  `info`; if the jail lacks the decoder, it fixes the jail once through
  Homebrew Channel, and only if that fails runs the service as root
  (`elevate-service`, undone by every install).
- **Fallback.** If the service is missing or fails, playback continues with
  hls.js at the same position. Expired links (24 h) are reported as such,
  and the web app reloads with a fresh one.

Playback on the TV:

- **Start** at the exact position asked for, playing 3–8 s after `load`.
- **Buffer** up to 64 MB or 600 s ahead (about a minute of 4K, more on calm
  scenes); the decoder is fed 3 s of video and 0.5 s of audio ahead.
- **Seek** playing again in 1–2.5 s, depending on the distance from the
  segment's keyframe.
- **Quality** switches are seamless at any size, 480p to 4K. HDR10 needs
  nothing: the pipeline reads it from the stream.
- **Dubs** of the same codec switch with no gap, stereo ↔ 5.1 included.
  AAC ↔ AC3 pauses the picture for up to 2 s, with no jump.
- **Cost:** ~34% of one core and ~110 MB of memory while playing 4K, of
  which our own work (download, TLS, feeding) is ~15%.

Adaptive bitrate, in the simulator on a real 4K film's segment sizes over
eight kinds of network (`cargo run -p abr-sim`, all traces):

| | stall time | stalls | average | at 4K | switches |
|---|---|---|---|---|---|
| hls.js | 10.5 s | 2.3 | 3.86 Mbps | 56% | 15.2 |
| ours | 3.5 s | 0.5 | 4.52 Mbps | 72% | 8.9 |

Ours predicts how long a segment will take to download (time to first
byte plus size over throughput, discounted by its recent prediction
errors), scores every combination of variants for the next five segments
for quality, stalls and switches, and takes the best plan's first step. It
abandons a download that would arrive after the buffer runs dry, fetches
queued low-quality segments again when bandwidth improves, and starts from
the last session's estimate (which the web app keeps). On the TV, a drop
from 40 to 3 Mbps for 150 s with 75 s buffered played without a stall, and
4K came back one segment after the network recovered.

## Options

How to play kino.watch's HLS on this TV:

- **The browser's `<video>` HLS player** (the "built-in" engine). It stalls
  on kino.watch's HLS4 master playlist (16 audio and 47 subtitle
  renditions) and offers no control over buffering or quality.
- **hls.js over MSE.** Works, and reaches the same hardware decoders
  (Chromium 53's MSE takes HEVC Main10 up to 4K, AAC, AC3, E-AC3). But it
  keeps a 30 s buffer in a memory-starved browser, its quality choices are
  simple, and changing the dub flushes all buffered audio. Kept as the
  fallback.
- **NDL DirectMedia**, the low-level decoder API game streaming apps use.
  Rejected: on this TV it accepts HEVC and decodes none of it.
- **LG's media pipeline** (`libplayerAPIs` and `libAcbAPI`, the path the
  browser's MSE takes), fed by our own process. Chosen: 4K HDR10 HEVC with
  AAC or AC3 5.1 plays with no errors, and we control everything before the
  decoder.

And the choices around it:

- **No audio transcoding.** Converting every dub to one codec would make
  dub changes seamless, but the sound should reach the TV's speakers or
  an audio system as kino.watch delivers it, and AC3 → AAC alone costs 83%
  of a core. A cross codec change reloads the pipeline instead.
- **Pure Rust.** LG's C++ library is called through its exported C++
  symbols; no C++ in the build.
- **rustls** for TLS: the TV's OpenSSL 1.0 is long past its end of life.
- **A Luna service, not a separate app**, so the web app stays in front and
  draws the interface over the video.

## Lessons learnt

The system:

- **The app jail.** An installed native service runs jailed, under the web
  app's jail (`/var/palm/jail/com.kinowatcher.app`). On 2019 k5lp and k3lp
  sets, this TV included, the Developer Mode jail profile leaves out
  `/dev/rtkmem`, and opening audio crashes inside LG's library. Starting
  LG's `jailer` once as root with the full `native` profile adds the device
  to the jail for good, and it survives reinstalls (Homebrew Channel does
  the same for apps it installs). The jailed service then plays 4K HDR10
  HEVC with 5.1 like the root one did. Inside the jail LG's decoder threads
  can't take real-time priority (`sched_setscheduler` errors in the log);
  no effect seen so far. Running as root through `elevate-service` also
  works, but every install undoes it.
- **Only the foreground app plays.** LG's app-switching control keeps the
  pipeline of the app in front, so the service plays under the web app's
  id. The Home button overlays the launcher and playback continues.
- **Subscriptions outlive a page reload** for a while, so the web app must
  stop the player itself.
- `pkill -f …/player-service` also kills Homebrew Channel's own shell; use
  `pkill -x player-service`.

The pipeline:

- **The clock** starts at 0 on load. Timestamps are fed relative to the
  first video frame and re-based at every seek. The position comes from
  `getCurrentPlaytime()`; the frame-ready event never fires in this mode.
- **Loading** completes only once both video and audio data arrive, and
  nothing renders until the app-switching control is told "playing" at
  that moment.
- **Seeking** is refused before loading completes, and drops everything fed
  before it, so the decoder needs a keyframe again. Decoding from the
  keyframe to the target runs at ~90 pictures/s in 4K; skipping the
  pictures nothing references (half of kino.watch's) halves the wait.
- **Memory.** Fed data must stay alive after `Feed` returns. Above ~6 MB of
  queued video the pipeline reports itself full and pauses for seconds. It
  needs ~10 s of video queued to start, 3 s to keep playing.
- **One audio codec per load.** AC3 fed to a pipeline loaded for AAC plays
  silently, so a codec change means a reload.
- **The AAC decoder resets on a channel count change**: a gap at every
  stereo ↔ 5.1 switch. Stereo AAC frames are therefore handed over as 5.1
  (`aac.rs`): the stereo pair copied bit for bit, silent centre, surround
  and LFE added. Not a transcode; it sounds the same. The web app's
  "Seamless dub switching" setting turns it off.

kino.watch's streams:

- **Playlist times are rounded**: an audio segment's first frame can come
  ~0.1 s after its listed start. After a seek or a dub change the end of the
  previous segment is fetched when needed, or the sound starts late.
- After a sudden 10× drop in bandwidth the estimate stays cautious for a
  few segments; flooring it at the last measured rate caused more stalls on
  erratic links in the simulator, so it stays cautious.

## Toolchain

- Rust target `armv7-unknown-linux-gnueabi`. The TV is 32-bit ARMv7 with
  the **softfp** ABI (`/lib/ld-linux.so.3`), so not `gnueabihf`:
  `rustup target add armv7-unknown-linux-gnueabi`.
- Linker and sysroot: the webOS homebrew SDK (openlgtv/buildroot-nc4,
  `arm-webos-linux-gnueabi_sdk-buildroot-x86_64.tar.gz`), unpacked in
  `../toolchain/` (gitignored) and relocated once with its
  `relocate-sdk.sh`. `.cargo/config.toml` points cargo at it, so
  `cargo build --release` here cross-compiles.
- The SDK's glibc is 2.12 (the TV has 2.24), and Rust's std needs
  `getauxval` (2.16+): `player/src/compat.rs` defines it.
- LG's `libplayerAPIs` uses the C++11 string ABI.

## Development

On the PC, against a mock decoder that keeps a playback clock and checks
decode order, keyframes and audio continuity:

    cargo test -p player --target x86_64-unknown-linux-gnu
    cargo run --release -p player --bin kwplay --target x86_64-unknown-linux-gnu -- \
        '<master URL>' --speed 4 --for 40 --at 10:audio=14 --at 20:seek=3000 --at 30:quality=672

The engine tests serve a synthetic title (two HEVC variants, two AAC dubs
and an AC3 dub) from a local HTTP server.

On the TV: `./package.sh player` wraps `kwplay` and the service (as
`com.kinowatcher.kwplay.service`) in a test IPK,
`target/<app id>_<version>_arm.ipk`; install it like the web app.
`kwplay --sink smp` plays through LG's pipeline when run as root with
`APPID` set to the app in front, whose page must be transparent.

Debugging the service:

- `touch /tmp/kwplayer.debug`: pipeline events and the engine's trace, with
  times, go to `/tmp/kwplayer.log`.
- `/tmp/kwplayer.rate` (Mbps) caps downloads, to try the ABR.
- `/tmp/kwplayer.cfg` overrides the feed leads (`audio_lead=0.5`).
- `luna://com.webos.service.tv.capture/executeOneShot` captures the screen,
  video included.

## Layout

```
player/src/
  hls.rs  fetch.rs  abr.rs  engine.rs    the player core (no TV dependencies)
  demux/      fMP4 and MPEG-TS into decoder units; nal.rs skips pictures
  aac.rs      stereo AAC as 5.1
  sink.rs     the decoder interface, and the mock one
  smp.rs      LG's media pipeline
  luna.rs     the Luna bus
  bin/player-service.rs  bin/kwplay.rs
player/webos/ the test package's appinfo and service files
abr-sim/      the ABR simulator
```
