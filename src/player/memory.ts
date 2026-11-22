// Remembered audio/subtitle choice per item (Android app: movie_tracks_<id>),
// so a choice carries across all episodes of a serial.

import { load, save } from "../storage";
import type { TrackInfo } from "./player";

export interface TrackMemory {
  audio?: string; // normalised track name
  audioOcc?: number; // which of several tracks with that name
  sub?: string; // subtitle label, or "off"
}

export function loadMemory(itemId: number): TrackMemory {
  try {
    return JSON.parse(load("tracks." + itemId) || "{}") || {};
  } catch (e) {
    return {};
  }
}

export function saveMemory(itemId: number, patch: TrackMemory): void {
  const m = loadMemory(itemId);
  Object.keys(patch).forEach((k) => ((m as any)[k] = (patch as any)[k]));
  save("tracks." + itemId, JSON.stringify(m));
}

/** "audio3:02. Кубик в Кубе (rus)" → "кубик в кубе (rus)" (player/C1432q.h). */
export function normalise(label: string): string {
  return String(label || "")
    .replace(/^[^:]*:/, "")
    .replace(/^\s*\d+\.\s*/, "")
    .trim()
    .toLowerCase();
}

/** Index among tracks with the same normalised name. */
export function occurrence(tracks: TrackInfo[], id: number): number {
  const name = normalise(tracks.filter((t) => t.id === id)[0].label);
  let n = 0;
  for (let i = 0; i < tracks.length && tracks[i].id !== id; i++) if (normalise(tracks[i].label) === name) n++;
  return n;
}

export function findRemembered(tracks: TrackInfo[], name: string, occ = 0): TrackInfo | null {
  let n = 0;
  for (let i = 0; i < tracks.length; i++) {
    if (normalise(tracks[i].label) !== name) continue;
    if (n === occ) return tracks[i];
    n++;
  }
  return null;
}

/** Default subtitle when nothing is remembered: a Russian forced track. */
export function forcedTrack(tracks: TrackInfo[]): TrackInfo | null {
  for (let i = 0; i < tracks.length; i++) {
    const l = tracks[i].label.toLowerCase();
    if (l.indexOf("forced") !== -1 && (l.indexOf("rus") === 0 || tracks[i].lang === "rus" || tracks[i].lang === "ru")) return tracks[i];
  }
  return null;
}
