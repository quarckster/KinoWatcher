// Intro / outro timings, fetched through the API's api2 proxy to IntroDB like
// the Android app does (a5/n.java). Only for serial episodes of items with an
// IMDb id. Results are kept in localStorage for 7 days (misses for 1 day).

import { log } from "../log";
import { load, save } from "../storage";
import { api } from "./client";
import { HttpError } from "./http";

export interface Segment {
  start: number; // seconds
  end: number;
}

export interface Segments {
  intro: Segment | null;
  outro: Segment | null;
}

const DAY = 86400000;

function seg(s: any): Segment | null {
  if (!s || s.end_ms === undefined || s.start_ms === undefined) return null;
  const start = Number(s.start_ms) / 1000;
  const end = Number(s.end_ms) / 1000;
  return end > start ? { start, end } : null;
}

function pad7(n: number): string {
  let s = String(n);
  while (s.length < 7) s = "0" + s;
  return s;
}

export async function introSegments(imdb: number, season: number, episode: number): Promise<Segments | null> {
  if (!imdb || !episode) return null;
  const key = "intro." + imdb + "." + season + "." + episode;
  try {
    const cached = JSON.parse(load(key) || "null");
    if (cached && Date.now() < cached.until) return cached.value;
  } catch (e) {
    // corrupt entry: refetch
  }
  let value: Segments | null = null;
  let ttl = 7 * DAY;
  try {
    const r = await api.extra("introdb/segments", { imdb_id: "tt" + pad7(imdb), season, episode });
    value = { intro: r.no_intro ? null : seg(r.intro), outro: r.no_outro ? null : seg(r.outro) };
  } catch (e) {
    if (e instanceof HttpError && e.status === 404) ttl = DAY;
    else {
      log("introdb: " + e, "warn");
      return null; // network trouble: don't cache
    }
  }
  save(key, JSON.stringify({ until: Date.now() + ttl, value }));
  return value;
}
