// Playback engine: native <video> HLS (the webOS media pipeline), hls.js
// (MSE), or KinoWatcher's own native player service (native/DESIGN.md),
// whose video plays under the page. Exposes one API for audio tracks,
// subtitle tracks, quality levels and media events whichever engine is in
// use. Unknowns on the TV are logged (see README).

import Hls from "hls.js";
import { log } from "../log";
import { t } from "../i18n";
import { CueOverlay } from "./cues";
import { ServiceMedia, type ServiceStatus } from "./service";

export type Engine = "native" | "hlsjs" | "service";

/** What the player screen needs from a media element. */
export interface MediaLike {
  currentTime: number;
  readonly duration: number;
  readonly paused: boolean;
  readonly buffered: { length: number; start(i: number): number; end(i: number): number };
  readonly videoWidth: number;
  readonly videoHeight: number;
  play(): Promise<void>;
  pause(): void;
}

const MEDIA_EVENTS = ["playing", "pause", "waiting", "canplay", "ended", "error"];
const BANDWIDTH_KEY = "kw_native_bandwidth";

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
  /** Service engine: the WebVTT blob: URL to show in the overlay. */
  _vtt?: string;
}

export class Player {
  readonly video: HTMLVideoElement;
  engine: Engine = "native";
  private hls: Hls | null = null;
  private service: ServiceMedia | null = null;
  private overlay: CueOverlay | null = null;
  private overlayTimer = 0;
  private subActive = -1;
  private levelChoice = -1;
  private capH = 0;
  /** Native player: stereo AAC dubs as 5.1 (seamless switches to and from 5.1 dubs). */
  stereoAs51 = true;
  private handlers: { [event: string]: (() => void)[] } = {};
  private blobUrls: string[] = [];
  onTracksChanged: () => void = () => {};
  onFatal: (msg: string) => void = () => {};
  /** The native player service failed for a reason other than expired links. */
  onEngineFailed: (msg: string) => void = () => {};

  constructor(video: HTMLVideoElement) {
    this.video = video;
    MEDIA_EVENTS.forEach((e) => video.addEventListener(e, () => {
      if (this.engine !== "service") this.emit(e);
    }));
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

  /** The media element of the current engine. */
  get media(): MediaLike {
    return this.service || this.video;
  }

  /** Media events (playing, pause, waiting, canplay, ended, error) of whichever engine plays. */
  on(event: string, f: () => void): void {
    (this.handlers[event] = this.handlers[event] || []).push(f);
  }

  private emit(event: string): void {
    (this.handlers[event] || []).slice().forEach((f) => f());
  }

  load(url: string, engine: Engine, startAt: number): void {
    this.teardown();
    this.engine = engine;
    log("Loading via " + engine + (startAt ? " from " + Math.floor(startAt) + "s" : "") + ": " + url);

    if (engine === "service") {
      this.loadService(url, startAt);
    } else if (engine === "hlsjs") {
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

  private loadService(url: string, startAt: number): void {
    const m = new ServiceMedia();
    this.service = m;
    MEDIA_EVENTS.forEach((e) => m.addEventListener(e, () => {
      if (this.service === m) this.emit(e);
    }));
    // The video plays under the page: let it show through.
    document.documentElement.classList.add("native-video");
    const overlay = (this.overlay = this.overlay || new CueOverlay());
    if (this.video.parentElement && overlay.el.parentElement !== this.video.parentElement) this.video.parentElement.insertBefore(overlay.el, this.video.nextSibling);
    this.overlayTimer = window.setInterval(() => overlay.update(m.currentTime), 200);
    let lastSaved = 0;
    m.onStatus = (s: ServiceStatus, prev: ServiceStatus) => {
      if (this.service !== m) return;
      const tracks = (x: ServiceStatus) => [(x.audioTracks || []).length, x.audio, (x.variants || []).length, x.variant, (x.subtitles || []).length].join();
      if (tracks(s) !== tracks(prev)) this.onTracksChanged();
      // Remember the throughput for the next start (the service picks the first quality from it).
      if (s.bandwidth && Date.now() - lastSaved > 30000) {
        lastSaved = Date.now();
        try {
          localStorage.setItem(BANDWIDTH_KEY, String(Math.round(s.bandwidth)));
        } catch (e) {
          /* storage full or blocked */
        }
      }
      if (s.state === "error" && prev.state !== "error") {
        log("Native player error: " + s.error + (s.expired ? " (links expired)" : ""), "err");
        if (s.expired) this.onFatal(t("playback_error", { e: s.error || "expired" }));
        else this.onEngineFailed(s.error || "?");
      }
    };
    let bandwidth = 0;
    try {
      bandwidth = Number(localStorage.getItem(BANDWIDTH_KEY)) || 0;
    } catch (e) {
      /* no storage */
    }
    m.load({ url, startMs: Math.round(startAt * 1000), quality: this.capH ? "max:" + this.capH : "auto", bandwidth, stereoAs51: this.stereoAs51 });
  }

  // ---- audio ----

  audioTracks(): TrackInfo[] {
    if (this.service) {
      const s = this.service.status;
      return (s.audioTracks || []).map((tr, i) => ({ id: i, label: tr.name || t("track_n", { n: i + 1 }), lang: tr.language || "", active: i === s.audio }));
    }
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
    if (this.service) {
      this.service.setAudio(id);
      this.onTracksChanged();
      return;
    }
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
    if (this.service) {
      return (this.service.status.subtitles || []).map((tr, i) => ({
        id: i,
        label: tr.name || tr.language || t("subtitles_n", { n: i + 1 }),
        lang: tr.language || "",
        active: i === this.subActive,
      }));
    }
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
    if (this.service && this.overlay) {
      const tr = (this.service.status.subtitles || [])[id];
      this.subActive = tr && tr.uri ? id : -1;
      if (tr && tr.uri) this.overlay.showHls(tr.uri);
      else this.overlay.clear();
    } else if (this.hls) {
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
    this.blobUrls.push(vttUrl);
    if (this.service) {
      // Shown by the overlay; no <track> (the <video> isn't playing).
      return { label, language: lang, kind: "subtitles", mode: "disabled", _external: true, _vtt: vttUrl } as unknown as TextTrack;
    }
    const el = document.createElement("track");
    el.kind = "subtitles";
    el.label = label;
    el.srclang = lang || "und";
    el.src = vttUrl;
    this.video.appendChild(el);
    (el.track as ExternalTrack)._external = true;
    el.addEventListener("error", () => log("Subtitle <track> failed to parse/load", "err"));
    return el.track;
  }

  showExternal(track: TextTrack | null): void {
    if (this.service && this.overlay) {
      const overlay = this.overlay;
      this.subActive = -1;
      const url = track && (track as ExternalTrack)._vtt;
      if (!url) return overlay.clear();
      fetch(url)
        .then((r) => r.text())
        .then((text) => overlay.showVtt(text))
        .catch((e) => log("External subtitles: " + e, "err"));
      return;
    }
    if (this.hls) {
      this.hls.subtitleDisplay = false;
      this.hls.subtitleTrack = -1;
    }
    const tt = this.video.textTracks;
    for (let i = 0; i < tt.length; i++) tt[i].mode = tt[i] === track ? "showing" : "disabled";
  }

  private hideExternal(): void {
    if (this.service && this.overlay) this.overlay.clear();
    const tt = this.video.textTracks;
    for (let i = 0; i < tt.length; i++) if ((tt[i] as ExternalTrack)._external) tt[i].mode = "disabled";
  }

  // ---- quality (hls.js only; native HLS adapts on its own) ----

  levels(): LevelInfo[] {
    if (this.service) return (this.service.status.variants || []).map((v, i) => ({ id: i, height: v.height, label: v.height + "p" }));
    if (!this.hls) return [];
    return this.hls.levels.map((l, i) => ({ id: i, height: l.height, label: l.height ? l.height + "p" : Math.round(l.bitrate / 1000) + " kbps" }));
  }

  /** -1 = automatic. */
  currentLevel(): number {
    if (this.service) return this.levelChoice;
    return this.hls ? (this.hls.autoLevelEnabled ? -1 : this.hls.currentLevel) : -1;
  }

  playingLevelHeight(): number {
    if (this.service) return this.service.videoHeight;
    if (!this.hls) return this.video.videoHeight;
    const l = this.hls.levels[this.hls.currentLevel];
    return l ? l.height : 0;
  }

  /** Numbers for the statistics overlay. */
  stats(): { width: number; height: number; bitrate: number; bandwidth: number; buffer: number; dropped: number | null } {
    if (this.service) {
      const sv = this.service;
      const variant = sv.variant();
      return {
        width: variant ? variant.width : 0,
        height: variant ? variant.height : 0,
        bitrate: variant ? variant.bandwidth : 0,
        bandwidth: sv.status.bandwidth || 0,
        buffer: (sv.status.bufferedMs || 0) / 1000,
        dropped: null,
      };
    }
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
    if (this.service) {
      this.capH = height;
      if (this.levelChoice < 0) this.service.setQuality("max:" + height);
      return;
    }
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
    if (this.service) {
      this.levelChoice = id;
      const v = (this.service.status.variants || [])[id];
      this.service.setQuality(id < 0 || !v ? (this.capH ? "max:" + this.capH : "auto") : v.height);
      this.onTracksChanged();
      return;
    }
    if (!this.hls) return;
    this.hls.currentLevel = id;
    this.onTracksChanged();
  }

  // ---- transport ----

  togglePlay(): void {
    const m = this.media;
    if (m.paused) m.play().catch(() => {});
    else m.pause();
  }

  seekTo(t: number): void {
    const v = this.media;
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
    if (this.service) {
      this.service.stop();
      this.service = null;
      clearInterval(this.overlayTimer);
      document.documentElement.classList.remove("native-video");
    }
    if (this.overlay) this.overlay.clear();
    this.subActive = -1;
    this.levelChoice = -1;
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
