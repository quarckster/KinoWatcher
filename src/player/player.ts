// Playback engine: native <video> HLS (the webOS media pipeline) or hls.js
// (MSE). Exposes one API for audio tracks, subtitle tracks and quality levels
// whichever engine is in use. Unknowns on the TV are logged (see README).

import Hls from "hls.js";
import { log } from "../log";
import { t } from "../i18n";

export type Engine = "native" | "hlsjs";

export interface TrackInfo {
  id: number;
  label: string;
  lang: string;
  active: boolean;
}

export interface LevelInfo {
  id: number;
  label: string;
  height: number;
}

export function nativeHlsSupported(): boolean {
  const v = document.createElement("video");
  return !!(v.canPlayType("application/vnd.apple.mpegurl") || v.canPlayType("application/x-mpegURL"));
}

function chromeMajor(): number {
  const m = /Chrom(?:e|ium)\/(\d+)/.exec(navigator.userAgent);
  return m ? parseInt(m[1], 10) : 0;
}

export function logCapabilities(): void {
  const v = document.createElement("video");
  log("UA: " + navigator.userAgent);
  log(
    "Native HLS canPlayType: '" + v.canPlayType("application/vnd.apple.mpegurl") + "'; video.audioTracks: " +
      ("audioTracks" in v ? "present" : "absent") + "; hls.js MSE: " + (Hls.isSupported() ? "yes" : "no"),
  );
  const ms = (window as any).MediaSource;
  if (ms && ms.isTypeSupported) {
    const probe = (label: string, type: string) => label + "=" + (ms.isTypeSupported(type) ? "y" : "n");
    log(
      "MSE codecs: " +
        [
          probe("avc", 'video/mp4; codecs="avc1.640028"'),
          probe("hevc", 'video/mp4; codecs="hvc1.1.6.L150.B0"'),
          probe("hev1", 'video/mp4; codecs="hev1.1.6.L150.B0"'),
          probe("aac", 'audio/mp4; codecs="mp4a.40.2"'),
          probe("ac3", 'audio/mp4; codecs="ac-3"'),
          probe("eac3", 'audio/mp4; codecs="ec-3"'),
        ].join(" "),
    );
  }
}

interface ExternalTrack extends TextTrack {
  _external?: boolean;
}

export class Player {
  readonly video: HTMLVideoElement;
  engine: Engine = "native";
  private hls: Hls | null = null;
  private blobUrls: string[] = [];
  onTracksChanged: () => void = () => {};
  onFatal: (msg: string) => void = () => {};

  constructor(video: HTMLVideoElement) {
    this.video = video;
    video.addEventListener("error", () => {
      const err = video.error;
      const msg = "<video> error: code " + (err ? err.code : "?") + (err && (err as any).message ? " " + (err as any).message : "");
      log(msg, "err");
      if (!this.hls) this.onFatal(msg);
    });
    video.addEventListener("loadedmetadata", () => {
      log("loadedmetadata: " + video.videoWidth + "x" + video.videoHeight + ", " + Math.round(video.duration) + "s", "ok");
      if (!this.hls) this.logNativeTracks();
    });
    const at = (video as any).audioTracks;
    if (at) {
      at.addEventListener("addtrack", () => this.onTracksChanged());
      at.addEventListener("change", () => this.onTracksChanged());
    }
    video.textTracks.addEventListener("addtrack", () => this.onTracksChanged());
  }

  load(url: string, engine: Engine, startAt: number): void {
    this.teardown();
    this.engine = engine;
    log("Loading via " + engine + (startAt ? " from " + Math.floor(startAt) + "s" : "") + ": " + url);

    if (engine === "hlsjs") {
      if (!Hls.isSupported()) {
        this.onFatal(t("hls_unsupported"));
        return;
      }
      const hls = new Hls({
        startPosition: startAt > 0 ? startAt : -1,
        // hls.js ships its worker as a prebuilt string that Babel can't
        // transpile; old Chromium may not parse it.
        enableWorker: chromeMajor() >= 60,
        // The 2019 TV has little memory to spare.
        backBufferLength: 30,
        maxBufferLength: 30,
        maxMaxBufferLength: 120,
      });
      this.hls = hls;
      hls.on(Hls.Events.MANIFEST_PARSED, (_e, data) => {
        log(
          "hls.js manifest: " + data.levels.map((l) => l.height + "p/" + (l.videoCodec || "?")).join(", ") +
            "; audio: " + hls.audioTracks.length + "; subtitles: " + hls.subtitleTracks.length,
          "ok",
        );
        this.video.play().catch((e) => log("play() rejected: " + e, "warn"));
        this.onTracksChanged();
      });
      hls.on(Hls.Events.AUDIO_TRACKS_UPDATED, () => this.onTracksChanged());
      hls.on(Hls.Events.SUBTITLE_TRACKS_UPDATED, () => this.onTracksChanged());
      hls.on(Hls.Events.AUDIO_TRACK_SWITCHED, () => this.onTracksChanged());
      hls.on(Hls.Events.LEVEL_SWITCHED, () => this.onTracksChanged());
      let recoveries = 0;
      hls.on(Hls.Events.ERROR, (_e, d) => {
        log("hls.js " + (d.fatal ? "FATAL " : "") + d.type + "/" + d.details, d.fatal ? "err" : "warn");
        if (!d.fatal) return;
        if (recoveries++ < 3 && d.type === Hls.ErrorTypes.NETWORK_ERROR) hls.startLoad();
        else if (recoveries < 3 && d.type === Hls.ErrorTypes.MEDIA_ERROR) hls.recoverMediaError();
        else this.onFatal(t("playback_error", { e: d.details }));
      });
      hls.loadSource(url);
      hls.attachMedia(this.video);
    } else {
      const v = this.video;
      const seek = () => {
        v.removeEventListener("loadedmetadata", seek);
        if (startAt > 0) v.currentTime = startAt;
      };
      v.addEventListener("loadedmetadata", seek);
      v.src = url;
      v.play().catch((e) => log("play() rejected: " + e, "warn"));
    }
  }

  // ---- audio ----

  audioTracks(): TrackInfo[] {
    if (this.hls) {
      const cur = this.hls.audioTrack;
      return this.hls.audioTracks.map((tr, i) => ({ id: i, label: tr.name || t("track_n", { n: i + 1 }), lang: tr.lang || "", active: i === cur }));
    }
    const list = (this.video as any).audioTracks;
    const out: TrackInfo[] = [];
    if (!list) return out;
    for (let i = 0; i < list.length; i++) {
      const tr = list[i];
      out.push({ id: i, label: tr.label || t("track_n", { n: i + 1 }), lang: tr.language || "", active: !!tr.enabled });
    }
    return out;
  }

  setAudioTrack(id: number): void {
    if (this.hls) {
      this.hls.audioTrack = id;
      return;
    }
    const list = (this.video as any).audioTracks;
    if (!list) return log("Native audioTracks API not available", "err");
    for (let i = 0; i < list.length; i++) list[i].enabled = i === id;
    this.onTracksChanged();
  }

  // ---- subtitles from the stream (hls4 manifest) ----

  textTracks(): TrackInfo[] {
    if (this.hls) {
      const cur = this.hls.subtitleDisplay ? this.hls.subtitleTrack : -1;
      return this.hls.subtitleTracks.map((tr, i) => ({ id: i, label: tr.name || tr.lang || t("subtitles_n", { n: i + 1 }), lang: tr.lang || "", active: i === cur }));
    }
    const out: TrackInfo[] = [];
    const tt = this.video.textTracks;
    for (let i = 0; i < tt.length; i++) {
      const tr = tt[i] as ExternalTrack;
      if (tr._external || (tr.kind !== "subtitles" && tr.kind !== "captions")) continue;
      out.push({ id: i, label: tr.label || tr.language || t("subtitles_n", { n: i + 1 }), lang: tr.language || "", active: tr.mode === "showing" });
    }
    return out;
  }

  /** Show stream subtitle track `id`, or none with -1. Hides external ones. */
  setTextTrack(id: number): void {
    this.hideExternal();
    if (this.hls) {
      this.hls.subtitleDisplay = id >= 0;
      this.hls.subtitleTrack = id;
    } else {
      const tt = this.video.textTracks;
      for (let i = 0; i < tt.length; i++) if (!(tt[i] as ExternalTrack)._external) tt[i].mode = i === id ? "showing" : "disabled";
    }
    this.onTracksChanged();
  }

  // ---- external subtitles (API subtitles[].url, for hls2/hls streams) ----

  addExternalSubtitle(vttUrl: string, label: string, lang: string): TextTrack {
    const el = document.createElement("track");
    el.kind = "subtitles";
    el.label = label;
    el.srclang = lang || "und";
    el.src = vttUrl;
    this.video.appendChild(el);
    (el.track as ExternalTrack)._external = true;
    this.blobUrls.push(vttUrl);
    el.addEventListener("error", () => log("Subtitle <track> failed to parse/load", "err"));
    return el.track;
  }

  showExternal(track: TextTrack | null): void {
    if (this.hls) {
      this.hls.subtitleDisplay = false;
      this.hls.subtitleTrack = -1;
    }
    const tt = this.video.textTracks;
    for (let i = 0; i < tt.length; i++) tt[i].mode = tt[i] === track ? "showing" : "disabled";
  }

  private hideExternal(): void {
    const tt = this.video.textTracks;
    for (let i = 0; i < tt.length; i++) if ((tt[i] as ExternalTrack)._external) tt[i].mode = "disabled";
  }

  // ---- quality (hls.js only; native HLS adapts on its own) ----

  levels(): LevelInfo[] {
    if (!this.hls) return [];
    return this.hls.levels.map((l, i) => ({ id: i, height: l.height, label: l.height ? l.height + "p" : Math.round(l.bitrate / 1000) + " kbps" }));
  }

  /** -1 = automatic. */
  currentLevel(): number {
    return this.hls ? (this.hls.autoLevelEnabled ? -1 : this.hls.currentLevel) : -1;
  }

  playingLevelHeight(): number {
    if (!this.hls) return this.video.videoHeight;
    const l = this.hls.levels[this.hls.currentLevel];
    return l ? l.height : 0;
  }

  /** Numbers for the statistics overlay. */
  stats(): { width: number; height: number; bitrate: number; bandwidth: number; buffer: number; dropped: number | null } {
    const v = this.video;
    const b = v.buffered;
    let buffer = 0;
    for (let i = 0; i < b.length; i++) if (b.start(i) <= v.currentTime && v.currentTime <= b.end(i)) buffer = b.end(i) - v.currentTime;
    const q = (v as any).getVideoPlaybackQuality ? (v as any).getVideoPlaybackQuality() : null;
    const dropped = q ? q.droppedVideoFrames : typeof (v as any).webkitDroppedFrameCount === "number" ? (v as any).webkitDroppedFrameCount : null;
    const level = this.hls ? this.hls.levels[this.hls.currentLevel] : null;
    return {
      width: v.videoWidth,
      height: v.videoHeight,
      bitrate: level ? level.bitrate : 0,
      bandwidth: this.hls ? this.hls.bandwidthEstimate : 0,
      buffer,
      dropped,
    };
  }

  /** Keep automatic quality at or below `height` (the default-quality setting). */
  capHeight(height: number): void {
    if (!this.hls) return;
    let cap = -1;
    this.hls.levels.forEach((l, i) => {
      if (l.height && l.height <= height && (cap < 0 || l.height > this.hls!.levels[cap].height)) cap = i;
    });
    if (cap >= 0) {
      this.hls.autoLevelCapping = cap;
      log("Quality capped at " + this.hls.levels[cap].height + "p", "ok");
    }
  }

  setLevel(id: number): void {
    if (!this.hls) return;
    this.hls.currentLevel = id;
    this.onTracksChanged();
  }

  // ---- transport ----

  togglePlay(): void {
    if (this.video.paused) this.video.play().catch(() => {});
    else this.video.pause();
  }

  seekTo(t: number): void {
    const v = this.video;
    const max = isFinite(v.duration) ? v.duration - 1 : t;
    v.currentTime = Math.max(0, Math.min(max, t));
  }

  destroy(): void {
    this.teardown();
  }

  private logNativeTracks(): void {
    const list = (this.video as any).audioTracks;
    if (!list) {
      log("Native: video.audioTracks absent — track switching needs hls.js", "warn");
    } else {
      const names: string[] = [];
      for (let i = 0; i < list.length; i++) names.push((list[i].label || "?") + "/" + (list[i].language || "?"));
      log("Native audioTracks (" + list.length + "): " + names.join(", "), list.length > 1 ? "ok" : "warn");
    }
    log("Native textTracks: " + this.textTracks().length);
    this.onTracksChanged();
  }

  private teardown(): void {
    if (this.hls) {
      this.hls.destroy();
      this.hls = null;
    }
    const v = this.video;
    v.pause();
    v.removeAttribute("src");
    while (v.firstChild) v.removeChild(v.firstChild);
    v.load();
    this.blobUrls.forEach((u) => URL.revokeObjectURL(u));
    this.blobUrls = [];
  }
}
