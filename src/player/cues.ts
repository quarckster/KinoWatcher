// Subtitles drawn by the page, for the native player (its video is under
// the page, where <video> text tracks can't reach): WebVTT parsing, HLS
// subtitle playlists (kino.watch: WebVTT segments of 10 minutes, cue times
// on the film's timeline) and an overlay showing the cues due.

import { log } from "../log";

export interface Cue {
  start: number;
  end: number;
  text: string;
}

function seconds(ts: string): number {
  const p = ts.trim().replace(",", ".").split(":");
  let s = 0;
  for (const x of p) s = s * 60 + parseFloat(x);
  return s;
}

/** Cues of a WebVTT document (an HLS segment may carry X-TIMESTAMP-MAP). */
export function parseVtt(text: string): Cue[] {
  const lines = text.replace(/^﻿/, "").replace(/\r\n?/g, "\n").split("\n");
  let offset = 0;
  const map = /X-TIMESTAMP-MAP=([^\n]*)/.exec(text);
  if (map) {
    const ts = /MPEGTS:(\d+)/.exec(map[1]);
    const local = /LOCAL:([\d:.]+)/.exec(map[1]);
    offset = (ts ? parseInt(ts[1], 10) / 90000 : 0) - (local ? seconds(local[1]) : 0);
  }
  const cues: Cue[] = [];
  for (let i = 0; i < lines.length; i++) {
    const m = /^\s*([\d:.,]+)\s+-->\s+([\d:.,]+)/.exec(lines[i]);
    if (!m) continue;
    const body: string[] = [];
    for (i++; i < lines.length && lines[i].trim() !== ""; i++) body.push(lines[i]);
    cues.push({ start: seconds(m[1]) + offset, end: seconds(m[2]) + offset, text: body.join("\n") });
  }
  return cues;
}

/** Fetch an HLS subtitle playlist's segments in order, handing over cues as they arrive. */
export async function loadHlsSubtitles(uri: string, onCues: (cues: Cue[]) => void, cancelled: () => boolean): Promise<void> {
  const resp = await fetch(uri);
  if (!resp.ok) throw new Error("subtitles: HTTP " + resp.status);
  const base = resp.url || uri;
  const segs = (await resp.text())
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l && l[0] !== "#")
    .map((l) => new URL(l, base).toString());
  for (const s of segs) {
    if (cancelled()) return;
    try {
      const r = await fetch(s);
      if (!r.ok) throw new Error("HTTP " + r.status);
      onCues(parseVtt(await r.text()));
    } catch (e) {
      log("Subtitle segment: " + e, "warn");
    }
  }
}

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

/** Cue text as HTML: escaped, keeping <i>, <b> and <u>, dropping other tags. */
export function cueHtml(text: string): string {
  return escapeHtml(text)
    .replace(/&lt;(\/?)([ibu])&gt;/g, "<$1$2>")
    .replace(/&lt;\/?[a-z][^&]*&gt;/gi, "")
    .split("\n")
    .map((l) => "<span>" + l + "</span>")
    .join("<br>");
}

/** The cues due at the current time, drawn over the video. */
export class CueOverlay {
  readonly el: HTMLElement;
  private cues: Cue[] = [];
  private shown = "";
  private generation = 0;

  constructor() {
    this.el = document.createElement("div");
    this.el.className = "sub-overlay";
  }

  /** Show the stream subtitle playlist at `uri` (replacing any before). */
  showHls(uri: string): void {
    const gen = ++this.generation;
    this.cues = [];
    this.render("");
    loadHlsSubtitles(uri, (c) => {
      if (gen === this.generation) this.cues = this.cues.concat(c);
    }, () => gen !== this.generation).catch((e) => log("Subtitles: " + e, "err"));
  }

  /** Show a WebVTT document (external subtitles). */
  showVtt(text: string): void {
    this.generation++;
    this.cues = parseVtt(text);
    this.render("");
  }

  clear(): void {
    this.generation++;
    this.cues = [];
    this.render("");
  }

  update(t: number): void {
    const due = this.cues.filter((c) => c.start <= t && t < c.end).map((c) => cueHtml(c.text));
    this.render(due.join("<br>"));
  }

  private render(html: string): void {
    if (html === this.shown) return;
    this.shown = html;
    this.el.innerHTML = html;
  }
}
