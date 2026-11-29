# Native experiments (Rust)

Rust code for the TV itself, separate from the web app. Two probes for a
possible native player on webOS 4:

- `ndl-probe`: LG's NDL DirectMedia (the low-level decoder API moonlight-tv
  uses). Result: H.264 only here, no HEVC.
- `smp-probe`: LG's Starfish media pipeline in BUFFERSTREAM mode, the path the
  browser's MSE (and so hls.js) uses, via `libplayerAPIs` + `libAcbAPI`.

`./package.sh <crate>` builds a crate and wraps it in a native-app IPK
(`target/<app id>_<version>_arm.ipk`); install it like the web app.

## Toolchain

- Rust target `armv7-unknown-linux-gnueabi`. The TV is 32-bit ARMv7 with the
  **softfp** ABI (`/lib/ld-linux.so.3`), so not `gnueabihf`.
  `rustup target add armv7-unknown-linux-gnueabi`
- Linker and sysroot: the webOS homebrew SDK (openlgtv/buildroot-nc4,
  `arm-webos-linux-gnueabi_sdk-buildroot-x86_64.tar.gz`), unpacked in
  `../toolchain/` (gitignored) and relocated once with its `relocate-sdk.sh`.
  It includes the NDL headers (`usr/include/libndl-media`).
- `.cargo/config.toml` points cargo (and the `cc` crate, for C++ shims) at the
  SDK compilers, so `cargo build --release` in this directory cross-compiles.
- The SDK's glibc is 2.12 (the TV has 2.24). Rust's std needs `getauxval`
  (glibc 2.16+), so `ndl-probe/src/compat.rs` defines it.

## ndl-probe

NDL registers on the Luna bus, so it only works for a process the app manager
knows: a copy run from `/tmp` fails (`LSRegisterPubPriv FAILED`). Launched as
an app it gets its parameters as argv[1] JSON and logs to `/tmp/ndl-probe.log`:

    luna-send -n 1 luna://com.webos.applicationManager/launch \
      '{"id":"com.kinowatcher.ndlprobe","params":{"mode":"open"}}'

But the app runs in LG's jail, and on this SoC (k5lp) the jail lacks
`/dev/rtkmem`: video opens, while any audio open segfaults in `libkadaptor`
(ss4s treats this as a broken jail and disables NDL). Running the installed
binary as root outside the jail works:

    APPID=com.kinowatcher.ndlprobe \
      /media/developer/apps/usr/palm/applications/com.kinowatcher.ndlprobe/ndl-probe av:aac2:1

Modes: `play:…` (see below), `open` (video at 1080p/4K with source types 1–4, then audio),
`audio:<pcm|aac2|aac6|ac3>[:<no-delay mode>]`, `av:…` (video first, then audio).

Findings so far (webOS TV Lite 4.10.2, k5lp):

- Init, video open (1080p and 4K) and audio open (PCM, AAC 2/6 ch, AC3 6 ch) all
  succeed outside the jail.
- NDL v1 only documents H.264 video; ss4s (moonlight-tv's media layer) only
  offers H.264 on webOS 4. The open call accepts any source value.
- `play:<dir>[:<source>[:<delay s>]]` feeds real HLS4 segments (fMP4 or TS
  video, TS/ADTS audio) in real time. With 30 s of 1080p HEVC Main10 (source 1
  and 2): every frame accepted, 0 frame callbacks, no picture; the AAC 5.1
  audio played. So NDL on this TV doesn't decode HEVC. (The probe has no window
  of its own, so a visible picture also needs a foreground surface.)

## smp-probe

Loads a `BUFFERSTREAM` pipeline through LG's C++ `StarfishMediaAPIs`
(`libplayerAPIs.so`, wrapped for Rust by `shim/starfish_c.cpp`) and registers
it with ACB (`libAcbAPI.so`: decoder grant, display window, HDR type), as
ss4s's `smp-webos4` module does. Then it feeds the same segment directories as
`ndl-probe play:` (frames as Annex B / ADTS with PTS in ns) and counts
`FRAMEREADY` events, one per decoded frame.

    APPID=com.kinowatcher.smpprobe \
      /media/developer/apps/usr/palm/applications/com.kinowatcher.smpprobe/smp-probe \
      play:/tmp/kwseg:<delay s>:<audio 0|1>:<hdr 0|1>

`SMP_CXX11_ABI=0|1` (build time) must match the TV's `libplayerAPIs.so`
(`nm -D` shows `_ZN17StarfishMediaAPIs4FeedB5cxx11EPKc` for the new ABI).

Findings (webOS TV Lite 4.10.2, k5lp, 2026-11-28):

- `libplayerAPIs` here uses the C++11 string ABI (`FeedB5cxx11`); no
  `setHdrInfo`. The pipeline runs **in our process** (GStreamer with
  `omxh265dec` + `dvovideosink`).
- ACB only keeps the pipeline of the **foreground app**: as
  `com.kinowatcher.smpprobe` (no window) it decoded 2 frames and ACB reported
  "ACB(pipeline) was destroyed". Playing on behalf of the web app
  (`SMP_APP_ID=com.kinowatcher.app`, web app in front) works.
- 1080p HEVC Main10 HDR10 + AAC 5.1, and + AC3 5.1: played 31 s to
  ENDOFSTREAM, 0 errors, 0 dropped, ~747/750 frames rendered (event 0x2f
  carries rendered frames per interval). The pipeline reports
  `"hdrType":"HDR10"` from the stream itself. Probe process: ~19% CPU,
  21 MB RSS.
- For comparison, the browser (Chromium 53) MSE accepts HEVC Main10 up to 4K,
  AAC, AC3 and E-AC3, so hls.js reaches the same decoders. The built-in
  `<video>` HLS player stalls on kino.watch's HLS4 master (16 audio + 47
  subtitle renditions; even 16 audio renditions alone stall at t=0) but plays
  a trimmed master with one audio rendition (served as `file:///tmp/…`;
  `data:` URLs are rejected). `video.audioTracks` is populated and
  `luna://com.webos.media/selectTrack` (public) answers for `video.mediaId`.

Watched and listened tests (same TV, sound to a soundbar over ARC, the web
app in front with a transparent page, 2026-11-28):

- **Picture under the web app**: with `html`/`body` backgrounds set to
  `transparent` (no `appinfo.json` change) the pipeline's video shows through
  and the page's own elements draw over it. AC3 5.1 is audible.
- **Same-codec audio join** (`SMP_AUDIO2`, AAC 5.1 dub ↔ AAC 5.1 original
  every 3 s, frames swapped at a frame boundary, no flush): seamless, also
  with audio fed 3 s ahead. A studio intro is a bad clip for this: it has
  its own silences.
- **Codec change mid-stream** (AAC ↔ AC3 in a pipeline loaded for AAC): the
  pipeline keeps playing and picks the new codec up, but with 0.5–1 s of
  silence at every change.
- **Quality switch** (`SMP_VIDEO_DIRS`, one variant per 10 s segment,
  parameter sets before each segment's first frame, `adaptiveStreaming` max
  size = the largest variant): 1080p → 480p → 720p and 1080p → 4K → 720p are
  seamless; `VIDEO_INFO` reports each new size. 4K HEVC Main10 HDR plays
  smoothly; the probe stays at ~19% of one core, 37 MB RSS with the whole
  clip in memory.
- **Seek** (`SMP_SEEK=6:20`, `Seek("<ms>")` then feeding from the next
  keyframe): returns in ~70 ms, `SEEKDONE` follows, the jump is instant and
  in sync, with a short gap in the sound.
- **Home button**: the launcher overlays the app, the page gets
  `visibilitychange` (hidden, then visible) and the pipeline keeps playing.

Audio conversion cost with the TV's own FFmpeg 3.3 (`libavcodec.so.57`, a
full build), 5.1 at 48 kHz, as a share of one core at real-time speed:
decode AAC 1.4%, decode AC3 2.2%, AAC → AC3 448 kbps 4.9%, AC3 → E-AC3
7.1%, AC3 → AAC 83%. So a pipeline that has to carry both codecs should be
loaded for AC3, with AAC tracks converted.

## luna-probe

A native Luna service in Rust: `com.kinowatcher.lunaprobe.service` answers
`/status` with its uid, whether `/dev/rtkmem` is reachable and who called.
`package.sh` adds the service to the IPK when the crate has
`webos/services.json` (`"engine": "native"`, `"executable"`).

    ./package.sh luna-probe
    luna-send -n 1 luna://com.kinowatcher.lunaprobe.service/status '{}'

Findings (same TV, 2026-11-28):

- The installer generates the service and role files under
  `/var/luna-service2-dev` and starts the binary on the first call, inside
  the jail: uid 5291, no `/dev/rtkmem`.
- After Homebrew Channel's
  `elevate-service com.kinowatcher.lunaprobe.service` (it rewrites `Exec` to
  the bare binary and widens the role) the service runs as root outside the
  jail, with `/dev/rtkmem` reachable. Not checked yet: whether a reinstall
  regenerates the files, so that elevation has to be repeated.
- The web app can call it with `PalmServiceBridge`, also from another
  package; the service sees the caller's app id (`com.kinowatcher.app`).

## player (step 1 of DESIGN.md)

The player core, independent of the TV's media pipeline: HLS playlists
(`hls.rs`), HTTPS downloads with progress (`fetch.rs`, ureq + rustls),
fMP4/TS demuxing into decoder units (`demux/`), adaptive bitrate (`abr.rs`)
and the engine (`engine.rs`: a loader thread and a feeder thread) that
feeds a `Sink`. `MockSink` stands in for the decoder: it keeps a playback
clock and checks decode order, keyframes and audio continuity.

    cargo test -p player --target x86_64-unknown-linux-gnu
    cargo run --release -p player --bin kwplay --target x86_64-unknown-linux-gnu -- \
        '<master URL>' --speed 4 --for 40 --at 10:audio=14 --at 20:seek=3000 --at 30:quality=672

`kwplay` also runs on the TV (`cargo build --release -p player --bin kwplay`,
copy to `/tmp`). The engine tests serve a synthetic title (two HEVC variants,
two AAC dubs and an AC3 dub) from a local HTTP server.

Findings (2026-11-28):

- Against the CDN on the PC: a 4K HDR HEVC film and an older H.264-in-TS
  title play through the mock decoder; seeks land on the segment's
  keyframe; an AAC → AAC dub change joins with no gap, AAC → AC3 with a
  10.7 ms overlap (frame lengths differ); a fixed quality shows within ~2 s
  (queued segments are dropped and refetched); back on auto, queued
  segments are upgraded.
- On the TV (`kwplay` from `/tmp`, mock decoder): rustls/ring work with the
  SDK's toolchain; ~100 Mbps from the CDN. CPU ~70% of one core during
  full-speed download bursts, ~5% otherwise. RSS ~105 MB with the full
  96 MB buffer of 4K, so the cap likely needs lowering (step 5), and
  downloads could be paced when the buffer is healthy.

## Playing through LG's pipeline (step 2, 2026-11-29)

`SmpSink` (`player/src/smp.rs`) calls `libplayerAPIs` through its C++
symbols and `libAcbAPI`; `kwplay --sink smp` plays a master URL on the TV
(installed as `com.kinowatcher.kwplay`; run its binary as root with
`APPID=com.kinowatcher.kwplay`, KinoWatcher in front with a transparent
page). Watched on the TV: 4K HDR from 10:00, dub changes, pause, seek to
50:00, all smooth and in sync.

What the pipeline needs, learned the hard way:

- **Clock**: `getCurrentPlaytime()` (ns) gives the position; FRAMEREADY
  never comes in this mode. ACB must be set to "playing" when LOADCOMPLETED
  arrives, or nothing renders.
- **Timestamps**: the clock starts at 0 when loaded, so a first frame
  stamped 594 s would show ten minutes later. Timestamps are fed relative
  to the first video unit, and every seek re-bases at the keyframe it lands
  on (no negative times, no reload for backward seeks).
- **Loading and seeking**: a pipeline completes loading only once it has
  data (video and audio), and `Seek` is refused before that; a seek drops
  everything fed before it, so after a seek the decoder needs a keyframe
  again. Hence: start at the keyframe opening the start segment, no seek;
  seek a loaded pipeline first, then feed from the keyframe. Seeks are
  issued from the feeding thread, which keeps feeding (SEEKDONE only comes
  once data arrives): playing again ~1.5–2.5 s after a seek.
- **Memory**: fed data must stay alive after `Feed` returns (the pipeline
  reads it later). The video queue is kept under 6 MB: at the declared 8 MB
  it answers BufferFull and pauses itself for seconds. It needs ~10 s of
  video queued to start (3 s to keep playing); audio 2 s.
- **Audio codecs**: the pipeline decodes only the codec it was loaded
  with (AC3 into an AAC pipeline is silent; declared AC3 with AAC data never
  loads). A dub change across codecs reloads it (held video from the last
  keyframe fed twice: to complete the load, and again after the seek):
  ~1 s pause, no jump. Same-codec changes stay seamless.
- **Engine**: the memory cap must never hold back audio that trails the
  video (after a dub change audio restarts at the position while video is
  minutes ahead), nor video under 10 s ahead.

## player-service (step 3, 2026-11-29)

`player/src/bin/player-service.rs` with `player/src/luna.rs`: the player as
a Luna service. Its name is its install directory (test package:
`com.kinowatcher.kwplay.service`; in the web app's package it will be
`com.kinowatcher.app.player`). Methods: `info`, `load`, `play`, `pause`,
`stop`, `seek`, `setAudio`, `setQuality`, `setWindow`, `status`
(subscribe: posted on changes, ~4×/s while playing). Only
`com.kinowatcher.app` (and luna-send from a root shell) may call it.
Debug log: `touch /tmp/kwplayer.debug`, read `/tmp/kwplayer.log`.

Tested from the KinoWatcher page with `PalmServiceBridge`:

- Elevation: after install the service runs jailed (uid 5455, no
  decoder access); Homebrew Channel's public `exec` running
  `elevate-service` and a restart makes it root with decoder access. A
  reinstall resets it. (`pkill -f …/player-service` also kills exec's own
  shell: use `pkill -x player-service`.)
- Load at 10:00, dub changes (incl. AAC → AC3), seek to 50:00, pause,
  fixed quality: all through the service, status posts as expected.
- Lifecycle: closing the web app drops its subscription; the service stops
  the pipeline within ~3 s (and the system then ends the process; the bus
  starts it again on the next call). An explicit `stop` keeps the service
  running; it exits after 30 s without player or subscribers. A page
  reload does not cancel the old page's subscription promptly, so the web
  app must call `stop` itself when leaving the player.

## In the web app (step 4, 2026-11-29)

`npm run package` puts `player-service` into the app's IPK as
`com.kinowatcher.app.player` (when `toolchain/` is present). The web app
(`src/player/service.ts`) checks it at launch and, after every install,
elevates it through Homebrew Channel's `exec` (tested: jailed uid 6913 →
root with decoder access in ~7 s). The player's third engine,
"KinoWatcher (native)", is the default unless another was chosen; while
it plays `html.native-video` makes the page transparent, and
`src/player/cues.ts` draws subtitles (kino.watch: WebVTT segments of 10
minutes on the film's timeline) in the chosen subtitle look. If the
service fails, playback continues with hls.js; expired links go through
the usual recovery. Leaving the player calls `stop`.

## Tuning (step 5, 2026-11-29)

- **Exact start**: a fresh pipeline starts at the requested position, not
  the keyframe before it (the data from the keyframe is kept, the pipeline
  seeks once loaded and is fed it again): playing ~3–8 s after `load`,
  first position exactly the one asked for.
- **Memory**: engine buffer cap 64 MB (about a minute of 4K, 90–100 s on
  calmer scenes; the ABR simulator's stalls barely change: 3.5 s against
  3.3 s at 96 MB), sink copies (held video, replay) 32 MB each. Service
  RSS ~110 MB while playing 4K.
- **CPU** while playing 4K with a full buffer: ~34% of one core for the
  whole process, of which ~15% is ours (download and TLS ~10%, feeding ~5%,
  main loop ~1%) and the rest LG's decoder and audio output threads running
  in the process. ~80% for the first seconds while the buffer fills.
- **Stereo ↔ 5.1 dub changes**: LG's AAC decoder resets on a channel count
  change (heard: a gap at 5.1 → stereo and stereo → 5.1, none at 5.1 → 5.1
  or stereo → stereo). `stereoAs51` hands stereo AAC frames over as 5.1
  (`player/src/aac.rs`; ~14 bytes a frame, 8 ms of CPU per 10 s of audio):
  heard on the TV with no gap at any change and the same loudness as
  plain stereo. `examples/upmix` converts an ADTS file for checking with
  ffmpeg (the decoded front pair matches the stereo original exactly).
- **Seeks and reloads**: the decoder has to decode from the keyframe (one
  per ~10 s segment) to the target at ~90 pictures/s in 4K. Pictures
  before the target that nothing references (half of kino.watch's: TRAIL_N
  in one temporal layer) are now not decoded: a seek 7.3 s past the
  keyframe 1.95 s → 1.02 s; an AAC ↔ AC3 reload ~2.7 s → ~2.0 s at worst
  (unload ~0.4 s and load ~0.3 s of it are LG's). Screen captures after
  each showed intact pictures.
- **Seek sound gap**: kino.watch's playlist times are rounded, and an
  audio segment's frames start up to ~0.1 s after its playlist time (50:00
  is at 50:00.101): a seek there began audio late. Fixed (the previous
  segment's last frames are fetched when needed).
- **Audio lead**: 0.3 s and 1 s both clean through the app (heard); 0.3 s
  felt slightly quicker on dub switches. Default 0.5 s.
- **ABR on the TV** (`/tmp/kwplayer.rate` cap): 40 → 3 Mbps for 150 s →
  40 Mbps with ~75 s buffered: no stall, 1008p within ~40 s (after two
  segments at 378p and two at 672p: right after a 10× drop the robust
  estimate is very cautious; flooring it at the last measured rate
  added stalls on erratic links in the simulator, so it stays), 4K again
  one segment after the cap lifted. A 30 s dip to 3 Mbps with 80 s
  buffered kept 4K throughout. In the simulator the planner keeps its
  level while the next segment would arrive with 40 s to spare: stalls
  unchanged, fewer quality switches and re-downloads.
- **Debug mode** (`touch /tmp/kwplayer.debug`): pipeline events and the
  engine trace with times in `/tmp/kwplayer.log`; `/tmp/kwplayer.rate`
  (Mbps) caps downloads; `/tmp/kwplayer.cfg` overrides feed leads
  (`audio_lead=0.5`). Screens can be captured with
  `luna://com.webos.service.tv.capture/executeOneShot` (video included).
