# Native player design

A native playback backend for KinoWatcher on webOS 4 (LG 43UM7100PLB, rooted):
one Rust binary that downloads kino.watch HLS streams and feeds LG's media
pipeline, controlled by the web app over the Luna bus. Agreed 2026-11-28; the
facts it rests on are in [README.md](README.md).

## Goals

- Parity with the hls.js player from the first usable version, then better:
  adaptive bitrate, seeking, dub switching, subtitles, progress reporting.
- Adaptive bitrate that starts at the right quality, stalls less and switches
  less than hls.js, with numbers to show it.
- Dub changes without silence or clicks wherever the codec stays the same.
- Audio reaches the soundbar untouched: **no transcoding**, in either
  direction.
- hls.js stays as the fallback when the service is missing or fails.

## Non-goals

- TVs that aren't rooted (the service needs root outside the app jail).
- DRM, live streams, casting.
- Rendering subtitles or any UI natively.

## Shape

```
┌─────────────────── KinoWatcher IPK ───────────────────────────┐
│ Web app (TypeScript)            │ Rust service (one binary)    │
│  catalog, auth, settings        │  com.kinowatcher.app.player  │
│  player UI, OSD, subtitles      │   hls    playlists, variants │
│  watch progress                 │   fetch  HTTPS, read-ahead   │
│                                 │   abr    quality decisions   │
│  PlayerBackend                  │   demux  fMP4, MPEG-TS       │
│   ├ NativeBackend ── Luna ─────►│   smp    LG media pipeline   │
│   └ HlsJsBackend (fallback)     │   luna   service, events     │
└─────────────────────────────────┴──────────────────────────────┘
```

- The web app passes one signed HLS master URL. The service never sees
  tokens or client secrets.
- The pipeline runs in the service's process and renders to the TV's video
  layer. During playback the web app's page background is transparent, so
  the video shows through and the page draws only controls and subtitles.
- The pipeline is created for the web app's id (`com.kinowatcher.app`): LG's
  app-switching control keeps only the foreground app's pipeline.

## The service

- Luna service `com.kinowatcher.app.player`, declared in the web app's
  package (`services.json` with `"engine": "native"`), started by the bus on
  the first call, exiting when idle.
- Needs Homebrew Channel's `elevate-service` once after install to run as
  root outside the jail (the jail has no access to the decoder).
- Answers only callers whose app id is `com.kinowatcher.app`.
- Pure Rust. LG's C++ player library (`libplayerAPIs`) is called through its
  exported C++ symbols directly; no C++ in the build.
- Writes only under `/tmp`. Never touches system partitions.

### Luna API

```
load      {url, audio, startMs, quality}    quality: "auto" or a height
play / pause / stop
seek      {ms}
setAudio  {index}
setQuality{quality}
setWindow {x, y, w, h}
status    (subscribe) → {state, positionMs, durationMs, bufferedMs,
                         variants, variant, audioTracks, audio,
                         subtitles, videoInfo{w, h, hdr},
                         bandwidthKbps, error}
```

`status` posts on every state change and about four times a second while
playing. Subtitle renditions are listed with their URLs; the web app fetches
and draws them, timed by `positionMs`.

## Streaming

- **Playlists:** master (variants, audio and subtitle renditions) and media
  playlists; HLS4 fMP4 video with TS audio, and TS video for older titles.
- **Buffer:** the decoder is fed about 3 s ahead. Everything further ahead
  waits in the service's memory, capped by bytes (80–100 MB to start, tuned
  against the TV's ~250 MB free), not by seconds.
- **Feeding:** video as Annex B with parameter sets before each segment's
  first frame; AAC as ADTS frames; AC3 as frames with their timestamps.
- **HDR:** nothing to do; the pipeline detects HDR10 from the stream.
- **Seek:** `Seek(ms)`, then feed from the keyframe at or before the target.
  Tune which audio frame restarts to shrink the short sound gap seen in
  testing.
- **Signed links** expire after 24 h: on HTTP 403 report `urlExpired`; the
  web app fetches a fresh link and reloads at the same position.

## Adaptive bitrate

What hls.js does: two moving averages of segment download speed (the lower
wins), a 500 kbps starting guess, the highest variant under 95% of the
estimate (70% to go up), abandoning a download that won't arrive in time, a
30 s / 60 MB buffer.

Ours:

1. **Predict download time, not speed.** For a segment of size S:
   time ≈ time to first byte + S ÷ throughput, refitted from recent
   downloads using bytes as they arrive. Lower the prediction by the recent
   prediction error (as RobustMPC does).
2. **Plan ahead.** Score every combination of variants for the next 5
   segments: quality, minus a heavy penalty for stalling, minus a penalty
   for switching. Take the first step of the best plan; repeat each segment.
   Real segment sizes are learned per variant as playback goes.
3. **Start at the right quality.** Keep the last throughput estimate across
   sessions and use it for the first segment.
4. **Abandon** a download predicted to arrive after the buffer runs dry.
5. **Replace queued segments.** When bandwidth improves, re-download
   low-quality segments still waiting in memory at a higher quality before
   they reach the decoder.
6. **Caps:** a manual quality setting; never above the panel (4K); step down
   if the pipeline reports dropped frames.

Quality switches need nothing special from the decoder: tested seamless
between 480p, 720p, 1080p and 4K with the largest size declared at load.

**Proof:** the `abr` module has no TV dependencies. A simulator on the PC
replays network traces (recorded on the TV, plus public datasets) through
both hls.js's rule and ours and compares startup time, average quality,
stall time and switch count. A debug overlay on the TV shows the live
estimate, buffer and decisions.

## Audio

No transcoding. Each dub is fed to the hardware decoder as kino.watch
delivers it.

- **Same codec (AAC ↔ AAC, AC3 ↔ AC3):** fetch the new dub's segment for
  the current position, then continue feeding from the new dub at the next
  frame boundary. No flush. Tested seamless. Audio is fed a shorter time
  ahead than video (0.5 s) so the change is heard quickly.
- **Stereo ↔ 5.1 AAC:** LG's AAC decoder resets when the channel count
  changes: up to a second of silence. With `stereoAs51` (the web app's
  "Seamless dub switching", on by default) stereo AAC frames reach the
  decoder as 5.1: the channel pair copied bit for bit to front left/right,
  with silent centre, surround and LFE elements added (`player/src/aac.rs`).
  Not a transcode; the decoded front pair is identical to the stereo
  original. Tested: no gap either way, same loudness through the soundbar.
- **Across codecs (AAC ↔ AC3):** LG's pipeline decodes only the audio
  codec it was loaded with (other audio plays silently; tested). So the
  pipeline is loaded again for the new codec, fed the held video from the
  last keyframe, and seeked to where the new audio starts: ~1.5–2 s of
  paused picture, no jump (tested). Most of it is LG's (unload ~0.4 s,
  load ~0.3 s); the decode from the keyframe skips pictures nothing
  references (`demux/nal.rs`), about halving it. Converting AAC to AC3
  (5% of a core) stays a possible opt-in later.

## Lifecycle

- **Home button:** the launcher overlays the app and the pipeline keeps
  playing; the page gets `visibilitychange`. Keep playing.
- **Another app or input in front:** LG destroys the pipeline. The service
  reports it; the web app saves the position and reloads on return.
- **Web app gone** (crash, closed): its `status` subscription drops; the
  service unloads the pipeline, releases the decoder and exits.
- **Service failure:** the web app falls back to hls.js at the last
  reported position.

## Web app changes

- `PlayerBackend` interface with `NativeBackend` and `HlsJsBackend`; pick
  native when the service answers, with a setting to force either.
- A transparent player mode: page background off, OSD and subtitles over
  the video.
- Subtitles drawn in HTML from `positionMs`.
- hls.js fallback: switch dubs with `nextAudioTrack` instead of
  `audioTrack`, which flushes all buffered audio.

## Layout

```
native/
  player/          the player crate
    src/hls.rs  fetch.rs  abr.rs  demux/  engine.rs  sink.rs   (step 1)
    src/smp.rs  luna.rs                                       (steps 2–3)
    src/aac.rs  demux/nal.rs                                  (step 5)
    src/bin/player-service.rs   the Luna service
    src/bin/kwplay.rs           command-line player (mock or LG's pipeline)
  abr-sim/         trace-driven simulator (runs on the PC)
```

`player/src/demux` grew out of the early probes' `mp4.rs` and `ts.rs`
(see README.md, "Early experiments").

## Steps

1. **Core on the PC:** playlist parsing, fetching with read-ahead, demuxing,
   the `abr` module and the simulator, tested against recorded kino.watch
   playlists with a mock sink.
2. **Pipeline binding:** `smp.rs` in pure Rust (LG's C++ symbols, ACB), a
   command-line player on the TV that plays a master URL end to end.
3. **Service:** the Luna API, events, lifecycle, the elevation step in the
   install flow.
4. **Web app:** `PlayerBackend`, transparent mode, OSD and subtitles, the
   fallback.
5. **Tuning on the TV:** ABR weights against the simulator and real use,
   the seek sound gap, the audio feed lead, the buffer cap.

## Decided details

- **TLS:** `rustls`, built into the binary. The TV's OpenSSL 1.0 is long
  past end of life.

## To find out during implementation

None of these needs a decision; each is settled by a test on the TV.

- ~~Whether an app update resets elevation~~: it does (every install
  regenerates the service files). The web app checks `info` (`elevated`)
  and, if needed, calls Homebrew Channel's public
  `luna://org.webosbrew.hbchannel.service/exec` with
  `elevate-service <service>; pkill -x player-service` (tested from the
  page).
- ~~How short the audio feed lead can be~~: 0.3 s played clean through
  the app (no clicks, switches slightly quicker than at 1 s); 0.5 s is the
  default, for margin.
- ~~Whether the AAC ↔ AC3 silence can be shortened~~: partly; see Audio.
- ~~The seek sound gap~~: kino.watch rounds playlist times, so an audio
  segment can start ~0.1 s after its playlist time; a seek there began
  audio late. Audio after a start, seek or dub switch now comes from the
  previous segment when needed.
- ~~Why some AAC ↔ AAC dub changes leave a gap~~: a channel count change
  (stereo ↔ 5.1) resets the decoder; solved by `stereoAs51` (see Audio).
