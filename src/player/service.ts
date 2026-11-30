// The native player: KinoWatcher's Rust service on the TV
// (native/README.md), driven over the Luna bus with PalmServiceBridge.
// ServiceMedia looks enough like an HTMLVideoElement (currentTime, paused,
// duration, buffered, play/pause and the usual events) for the player
// screen to drive it the same way.

import { APP_VERSION } from "../config";
import { log } from "../log";

const SERVICE = "luna://com.kinowatcher.app.player/";
const HBCHANNEL_EXEC = "luna://org.webosbrew.hbchannel.service/exec";
// The service runs in the app's jail. On some 2019 chips (k5lp, k3lp) the
// Developer Mode jail lacks /dev/rtkmem, which the decoder needs: starting
// LG's jailer once with the full native profile adds the device, and it
// stays (Homebrew Channel does the same for the apps it installs).
const JAIL_FIX =
  "[ -c /dev/rtkmem ] && /usr/bin/jailer -t native -p /media/developer/apps/usr/palm/applications/com.kinowatcher.app -i com.kinowatcher.app /bin/true";
// The last resort: Homebrew Channel's elevate-service makes the service run
// as root outside the jail until the next install.
const ELEVATE =
  "/media/developer/apps/usr/palm/services/org.webosbrew.hbchannel.service/elevate-service com.kinowatcher.app.player; pkill -x player-service";

interface LunaHandle {
  cancel(): void;
}

// Bridges must stay referenced while their calls are open.
const live: { [id: number]: any } = {};
let nextId = 1;

/** Call a Luna method; `onReply` gets every reply (subscriptions). */
export function lunaCall(uri: string, params: object, onReply: (r: any) => void): LunaHandle {
  const Bridge = (window as any).PalmServiceBridge;
  const id = nextId++;
  if (!Bridge) {
    setTimeout(() => onReply({ returnValue: false, errorText: "no PalmServiceBridge" }), 0);
    return { cancel() {} };
  }
  const b = new Bridge();
  live[id] = b;
  b.onservicecallback = (text: string) => {
    let r: any;
    try {
      r = JSON.parse(text);
    } catch (e) {
      r = { returnValue: false, errorText: "bad reply: " + text };
    }
    onReply(r);
  };
  b.call(uri, JSON.stringify(params));
  return {
    cancel() {
      try {
        b.cancel();
      } catch (e) {
        /* already closed */
      }
      delete live[id];
    },
  };
}

/** One reply, or a timeout error. */
export function lunaOnce(uri: string, params: object, timeoutMs = 5000): Promise<any> {
  return new Promise((resolve) => {
    let done = false;
    const h = lunaCall(uri, params, (r) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      h.cancel();
      resolve(r);
    });
    const timer = window.setTimeout(() => {
      if (done) return;
      done = true;
      h.cancel();
      resolve({ returnValue: false, errorText: "timeout" });
    }, timeoutMs);
  });
}

function ready(info: any): boolean {
  return !!(info && info.returnValue && info.decoderAccess);
}

/** A service from another build (e.g. one left running from before an update) still works, but say so. */
function checkVersion(info: any): void {
  if (info && info.version && info.version !== APP_VERSION) {
    log("Native player " + info.version + " is not the app's version (" + APP_VERSION + ")", "warn");
  }
}

let availability: Promise<boolean> | null = null;
let known: boolean | null = null;

/** The last probe's answer, null before it finished. */
export function serviceKnown(): boolean | null {
  return known;
}

/**
 * Whether the native player can run here (the service is installed and,
 * after fixing its jail or elevating it if needed, has the decoder).
 * Checked once per launch.
 */
export function serviceAvailable(): Promise<boolean> {
  if (!availability) {
    availability = probe().then((ok) => {
      known = ok;
      return ok;
    });
  }
  return availability;
}

async function probe(): Promise<boolean> {
  if (!(window as any).PalmServiceBridge) return false;
  const info = await lunaOnce(SERVICE + "info", {}, 4000);
  if (!info.returnValue) {
    log("Native player: not available (" + (info.errorText || "no service") + ")", "warn");
    return false;
  }
  checkVersion(info);
  if (ready(info)) {
    log("Native player " + info.version + ": ready", "ok");
    return true;
  }
  log("Native player " + info.version + ": no decoder in its jail, fixing the jail via Homebrew Channel", "warn");
  const fixed = await viaHomebrew(JAIL_FIX);
  if (!fixed) return false;
  log("Native player after the jail fix: " + JSON.stringify(fixed), ready(fixed) ? "ok" : "warn");
  if (ready(fixed)) return true;
  log("Native player: elevating via Homebrew Channel", "warn");
  const elevated = await viaHomebrew(ELEVATE);
  if (!elevated) return false;
  log("Native player after elevation: " + JSON.stringify(elevated), ready(elevated) ? "ok" : "err");
  return ready(elevated);
}

/**
 * Run a root command through Homebrew Channel, then ask the service again;
 * null when Homebrew Channel isn't there.
 */
async function viaHomebrew(command: string): Promise<any> {
  const r = await lunaOnce(HBCHANNEL_EXEC, { command }, 20000);
  if (!r.returnValue && r.errorText && /Unknown service|not found|timeout/i.test(r.errorText)) {
    log("Native player: Homebrew Channel unavailable (" + r.errorText + ")", "err");
    return null;
  }
  await new Promise((res) => setTimeout(res, 800));
  return lunaOnce(SERVICE + "info", {}, 4000);
}

export interface ServiceStatus {
  state: "idle" | "loading" | "buffering" | "playing" | "paused" | "ended" | "error";
  positionMs?: number;
  durationMs?: number;
  bufferedMs?: number;
  variants?: { width: number; height: number; bandwidth: number; hdr: boolean }[];
  variant?: number | null;
  audioTracks?: { name: string; language: string | null; default: boolean; codec: string | null }[];
  audio?: number;
  subtitles?: { name: string; language: string | null; forced: boolean; uri: string | null }[];
  bandwidth?: number;
  stalls?: number;
  error?: string | null;
  expired?: boolean;
}

export interface LoadParams {
  url: string;
  startMs: number;
  audio?: number;
  quality?: string | number;
  bandwidth?: number;
  /** Stereo AAC dubs handed to the decoder as 5.1: no gap switching to or from a 5.1 dub. */
  stereoAs51?: boolean;
}

type Listener = () => void;

/** A media element backed by the native player service. */
export class ServiceMedia {
  status: ServiceStatus = { state: "idle" };
  private statusAt = 0;
  private sub: LunaHandle | null = null;
  private listeners: { [event: string]: Listener[] } = {};
  /** A seek not yet reflected in the status. */
  private seekingTo: number | null = null;
  onStatus: (s: ServiceStatus, prev: ServiceStatus) => void = () => {};

  load(p: LoadParams): void {
    this.status = { state: "loading", positionMs: p.startMs };
    this.statusAt = Date.now();
    this.seekingTo = null;
    if (!this.sub) {
      this.sub = lunaCall(SERVICE + "status", { subscribe: true }, (s) => this.onReply(s));
    }
    this.call("load", p);
  }

  private onReply(s: any): void {
    if (!s || s.returnValue === false) {
      if (s && s.errorText) log("Native player status: " + s.errorText, "err");
      return;
    }
    const prev = this.status;
    this.status = s as ServiceStatus;
    this.statusAt = Date.now();
    if (this.seekingTo !== null && s.state === "playing") this.seekingTo = null;
    if (prev.state !== s.state) {
      if (s.state === "playing") {
        this.emit("playing");
        this.emit("canplay");
      } else if (s.state === "paused") this.emit("pause");
      else if (s.state === "buffering" || s.state === "loading") this.emit("waiting");
      else if (s.state === "ended") this.emit("ended");
      else if (s.state === "error") this.emit("error");
    }
    this.onStatus(this.status, prev);
  }

  private call(method: string, params: object = {}): void {
    lunaCall(SERVICE + method, params, (r) => {
      if (r && r.returnValue === false) log("Native player " + method + ": " + r.errorText, "err");
    });
  }

  // ---- the parts of HTMLVideoElement the player screen uses ----

  get currentTime(): number {
    if (this.seekingTo !== null) return this.seekingTo;
    const base = (this.status.positionMs || 0) / 1000;
    if (this.status.state !== "playing") return base;
    // Between status posts (~4/s) the clock runs on.
    return base + Math.min(1, (Date.now() - this.statusAt) / 1000);
  }

  set currentTime(t: number) {
    this.seekingTo = t;
    this.call("seek", { ms: Math.round(t * 1000) });
  }

  get duration(): number {
    return this.status.durationMs ? this.status.durationMs / 1000 : NaN;
  }

  get paused(): boolean {
    return this.status.state === "paused" || this.status.state === "idle" || this.status.state === "ended" || this.status.state === "error";
  }

  get buffered(): { length: number; start(i: number): number; end(i: number): number } {
    const t = this.currentTime;
    const b = (this.status.bufferedMs || 0) / 1000;
    return { length: 1, start: () => t, end: () => t + b };
  }

  get videoWidth(): number {
    const v = this.variant();
    return v ? v.width : 0;
  }

  get videoHeight(): number {
    const v = this.variant();
    return v ? v.height : 0;
  }

  variant(): { width: number; height: number; bandwidth: number; hdr: boolean } | null {
    const vs = this.status.variants || [];
    const i = this.status.variant;
    return typeof i === "number" && vs[i] ? vs[i] : null;
  }

  play(): Promise<void> {
    this.call("play");
    return Promise.resolve();
  }

  pause(): void {
    this.call("pause");
  }

  setAudio(index: number): void {
    this.status.audio = index;
    this.call("setAudio", { index });
  }

  setQuality(q: string | number): void {
    this.call("setQuality", { quality: q });
  }

  addEventListener(event: string, f: Listener): void {
    (this.listeners[event] = this.listeners[event] || []).push(f);
  }

  removeEventListener(event: string, f: Listener): void {
    this.listeners[event] = (this.listeners[event] || []).filter((x) => x !== f);
  }

  private emit(event: string): void {
    (this.listeners[event] || []).slice().forEach((f) => {
      try {
        f();
      } catch (e) {
        log("Native player " + event + " handler: " + e, "err");
      }
    });
  }

  /** Stop playback and release the decoder. */
  stop(): void {
    this.call("stop");
    if (this.sub) {
      this.sub.cancel();
      this.sub = null;
    }
    this.status = { state: "idle" };
  }
}
