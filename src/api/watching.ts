// Resume points and watched flags. Policy (docs/reference/api.md §8):
// report on pause / start / stop / error like the Android app, skip reports
// within MARKTIME_MIN_DELTA_S of the last one, plus a periodic report while
// playing (driven by the player). Finished = reached the end, or stopped past
// WATCHED_PERCENT.

import { MARKTIME_MIN_DELTA_S, WATCHED_PERCENT } from "../config";
import { log } from "../log";
import { api } from "./client";
import type { Params } from "./http";
import type { Episode } from "./items";

function baseData(ep: Episode): Params {
  const d: Params = { id: ep.itemId, video: ep.video };
  if (ep.season !== undefined) d.season = ep.season;
  return d;
}

export function markTime(ep: Episode, seconds: number): Promise<any> {
  const d = baseData(ep);
  d.time = Math.floor(seconds);
  return api.get("watching/marktime", d);
}

/** Set the watched flag of one video/episode (status 1 = watched, 0 = not). */
export function setWatched(ep: Episode, watched: boolean): Promise<any> {
  const d = baseData(ep);
  d.status = watched ? 1 : 0;
  return api.get("watching/toggle", d);
}

/** Toggle the whole item (movie) or a whole season. */
export function toggleWatchedAll(itemId: number, season?: number): Promise<any> {
  const d: Params = { id: itemId };
  if (season !== undefined) d.season = season;
  return api.get("watching/toggle", d);
}

/** Per-episode reporter used by the player. */
export class WatchReporter {
  private lastSent = -1000;
  private finished = false;

  constructor(private ep: Episode) {}

  /** Report the position unless it's within a few seconds of the last report. */
  report(t: number, why: string): void {
    if (this.finished || !isFinite(t)) return;
    if (Math.abs(t - this.lastSent) < MARKTIME_MIN_DELTA_S) return;
    this.lastSent = t;
    markTime(this.ep, t)
      .then(() => log("marktime " + Math.floor(t) + "s (" + why + ")"))
      .catch((e) => log("marktime failed: " + e, "warn"));
  }

  /** Reached the end (or the user skipped to the next episode during the outro). */
  finish(): void {
    if (this.finished) return;
    this.finished = true;
    if (this.ep.watching.status === 1) return;
    this.ep.watching = { status: 1, time: 0 };
    setWatched(this.ep, true)
      .then(() => log("Marked watched: " + this.ep.itemId + " " + (this.ep.season ? "s" + this.ep.season : "") + "e" + this.ep.video, "ok"))
      .catch((e) => log("toggle failed: " + e, "warn"));
  }

  /** Stopped by the user at `t` of `duration`. */
  stop(t: number, duration: number): void {
    if (this.finished) return;
    const d = duration || this.ep.duration;
    if (d > 0 && (100 * t) / d >= WATCHED_PERCENT) this.finish();
    else {
      this.ep.watching = { status: 0, time: t };
      this.report(t, "stop");
    }
  }
}
