// Items, lists and playlists. Field names: docs/reference/api.md §5.

import { DEFAULT_QUALITY, DEFAULT_STREAM_TYPE, type StreamType } from "../config";
import { log } from "../log";
import { api } from "./client";
import type { Params } from "./http";
import { t } from "../i18n";
import { ANIME_GENRE, toggleOn } from "../settings";

export interface MediaFile {
  quality: string;
  quality_id?: number;
  codec?: string;
  w?: number;
  h?: number;
  url?: { [streamType: string]: string };
  urls?: { [streamType: string]: string };
}

export interface Subtitle {
  lang?: string;
  url: string;
  shift?: number;
  embed?: boolean;
}

export interface Watching {
  status: number; // -1 not started, 0 in progress, 1 watched
  time: number;
}

/** One playable video: a movie, a part of a multi-part movie, or an episode. */
export interface Episode {
  itemId: number;
  mediaId: number;
  season?: number; // season number, serial-like items only
  video: number; // episode / part number
  episodeTitle: string;
  thumbnail: string;
  duration: number;
  watching: Watching;
  files: MediaFile[];
  subtitles: Subtitle[];
  audios: any[];
}

export type ListResult = { items: any[]; page: number; pages: number };

const LIST_CACHE_MS = 10 * 60 * 1000; // Android app: list pages cached 10 min

// ---- item helpers -----------------------------------------------------------

export function isSerial(item: any): boolean {
  return ["serial", "docuserial", "tvshow"].indexOf(item.type) !== -1 || !!(item.seasons && item.seasons.length);
}

/** "Название / Original title" → ["Название", "Original title"]. */
export function splitTitle(title: string): [string, string] {
  const parts = String(title || "").split(" / ");
  return [parts[0], parts.slice(1).join(" / ")];
}

export function posterUrl(item: any, size: "small" | "medium" | "big" | "wide" = "medium"): string {
  const p = item && item.posters;
  if (!p) return "";
  return p[size] || p.medium || p.big || p.small || "";
}

export function episodeLabel(ep: { season?: number; video: number }): string {
  return ep.season ? "S" + ep.season + " E" + ep.video : t("part_n", { n: ep.video });
}

export function bestQualityLabel(item: any): string {
  const q = Number(item.quality) || 0;
  if (q >= 2160) return "4K";
  if (q >= 1080) return "1080p";
  if (q >= 720) return "720p";
  return q ? q + "p" : "";
}

// ---- requests ----------------------------------------------------------------

export async function getItem(id: number | string): Promise<any> {
  return (await api.get("items/" + id, { nolinks: 0 })).item;
}

/** Settings → "Hide anime" (Android app: anime): drop genre 25 from lists. */
export function visibleItems(items: any[]): any[] {
  if (!toggleOn("hide_anime")) return items;
  return items.filter((it) => !(it.genres || []).some((g: any) => Number(g.id) === ANIME_GENRE));
}

function toList(resp: any, page: number): ListResult {
  const p = resp.pagination || {};
  return {
    items: visibleItems(resp.items || []),
    page,
    pages: Number(p.total) || (resp.items && resp.items.length ? page : 0),
  };
}

/** /items with filters (type, genre, sort, quality…). Pages are 1-based. */
export async function listItems(params: Params, page = 1): Promise<ListResult> {
  const q: Params = { perpage: 20, page };
  Object.keys(params).forEach((k) => (q[k] = params[k]));
  return toList(await api.get("items", q, { cacheMs: LIST_CACHE_MS }), page);
}

/** /items/fresh|popular|hot. */
export async function listShortcut(shortcut: "fresh" | "popular" | "hot", params: Params, page = 1): Promise<ListResult> {
  const q: Params = { perpage: 20, page };
  Object.keys(params).forEach((k) => (q[k] = params[k]));
  return toList(await api.get("items/" + shortcut, q, { cacheMs: LIST_CACHE_MS }), page);
}

export async function similarItems(id: number): Promise<any[]> {
  return visibleItems((await api.get("items/similar", { id }, { cacheMs: LIST_CACHE_MS })).items || []);
}

export async function watchingSerials(subscribed: 0 | 1): Promise<any[]> {
  return (await api.get("watching/serials", { subscribed })).items || [];
}

export async function watchingMovies(): Promise<any[]> {
  return (await api.get("watching/movies")).items || [];
}

export async function history(perpage = 20, page = 1): Promise<any[]> {
  return (await api.get("history", { perpage, page })).history || [];
}

export async function vote(id: number, like: boolean): Promise<any> {
  return api.get("items/vote", { id, like: like ? 1 : 0 });
}

export async function toggleWatchlist(id: number): Promise<boolean> {
  return !!(await api.get("watching/togglewatchlist", { id })).watching;
}

/** Backdrop image URL via the api2 proxy (Android app). Empty when unknown. */
export async function backdropUrl(item: any): Promise<string> {
  if (!item.imdb) return "";
  try {
    const text: string = await api.extra("v1/backdrop/" + item.imdb, { kp_id: item.id }, { text: true, cacheMs: 3600000 });
    const url = String(text || "").trim().replace(/^"|"$/g, "");
    return /^https?:\/\//.test(url) ? url : "";
  } catch (e) {
    log("backdrop: " + e, "warn");
    return "";
  }
}

// ---- playlists ---------------------------------------------------------------

function toEpisode(item: any, v: any, video: number, season?: number): Episode {
  const w = v.watching || {};
  return {
    itemId: item.id,
    mediaId: Number(v.id) || 0,
    season,
    video,
    episodeTitle: v.title || "",
    thumbnail: v.thumbnail || "",
    duration: Number(v.duration) || 0,
    watching: {
      status: w.status !== undefined ? Number(w.status) : v.watched !== undefined ? Number(v.watched) : -1,
      time: Number(w.time) || 0,
    },
    files: v.files || [],
    subtitles: v.subtitles || [],
    audios: v.audios || [],
  };
}

/**
 * Everything playable in an item, in order: every episode of every season
 * for serials, every part for multi-part movies, else the single video.
 */
export function buildPlaylist(item: any): Episode[] {
  const out: Episode[] = [];
  if (item.seasons && item.seasons.length) {
    item.seasons.forEach((s: any, si: number) => {
      const sn = Number(s.number) || si + 1;
      (s.episodes || []).forEach((e: any, ei: number) => out.push(toEpisode(item, e, Number(e.number) || ei + 1, sn)));
    });
  } else if (item.videos && item.videos.length) {
    item.videos.forEach((v: any, vi: number) => out.push(toEpisode(item, v, Number(v.number) || vi + 1)));
  }
  return out;
}

/** Where "Смотреть" starts: the first episode that isn't watched yet. */
export function startIndex(playlist: Episode[]): number {
  for (let i = 0; i < playlist.length; i++) if (playlist[i].watching.status !== 1) return i;
  return 0;
}

/** Resume position: only for "in progress", and not in the last 15 s. */
export function resumeTime(ep: Episode): number {
  const t = ep.watching.time;
  if (ep.watching.status === 1 || t < 5) return 0;
  if (ep.duration && t >= ep.duration - 15) return 0;
  return t;
}

export function seasonsOf(playlist: Episode[]): number[] {
  const seen: number[] = [];
  playlist.forEach((e) => {
    if (e.season !== undefined && seen.indexOf(e.season) === -1) seen.push(e.season);
  });
  return seen;
}

// ---- stream URLs -------------------------------------------------------------

function qualityRank(f: MediaFile): number {
  return Number(f.quality_id) || parseInt(f.quality, 10) || 0;
}

function urlsOf(f: MediaFile): { [k: string]: string } {
  return f.url || f.urls || {};
}

export function qualities(ep: Episode): string[] {
  return ep.files
    .slice()
    .sort((a, b) => qualityRank(a) - qualityRank(b))
    .map((f) => f.quality);
}

/**
 * The Android app's choice (model/O.G): "best" = highest quality_id, else the
 * named quality, else best; hls4 falls back to hls. The URL is used as
 * returned (no `loc=` rewriting: the CDN location is a device setting).
 */
export function streamUrl(
  ep: Episode,
  streamType: StreamType = DEFAULT_STREAM_TYPE,
  quality: string = DEFAULT_QUALITY,
  ac3Default = false,
): string | null {
  if (!ep.files.length) return null;
  const sorted = ep.files.slice().sort((a, b) => qualityRank(b) - qualityRank(a));
  let file = sorted[0];
  if (quality !== "best") {
    for (let i = 0; i < sorted.length; i++) if (sorted[i].quality === quality) file = sorted[i];
  }
  const urls = urlsOf(file);
  let url = urls[streamType] || "";
  if (!url && streamType === "hls4") url = urls.hls || "";
  if (!url) {
    // The requested type isn't there at all; take whatever HLS this file has.
    url = urls.hls4 || urls.hls2 || urls.hls || "";
  }
  if (!url) return null;
  if (ac3Default && streamType === "hls4") url += (url.indexOf("?") === -1 ? "?" : "&") + "ac3default=1";
  return url;
}

/**
 * The docs announce that items/{id} will stop returning links
 * (nolinks=1 by default); then they come from items/media-links.
 */
export async function ensureLinks(ep: Episode): Promise<void> {
  const hasUrls = ep.files.some((f) => Object.keys(urlsOf(f)).length > 0);
  if (hasUrls || !ep.mediaId) return;
  log("No links in item for media " + ep.mediaId + ", fetching items/media-links", "warn");
  const resp = await api.get("items/media-links", { mid: ep.mediaId });
  ep.files = resp.files || [];
  if (resp.subtitles && resp.subtitles.length) ep.subtitles = resp.subtitles;
}
