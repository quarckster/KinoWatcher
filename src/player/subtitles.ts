// SPIKE unknown #3: kino.watch subtitle format. If it's SRT, convert to WebVTT
// so a <track> element can render it.

import { log } from "../log";

export function srtToVtt(srt: string): string {
  const body = srt
    .replace(/^﻿/, "")
    .replace(/\r\n?/g, "\n")
    // 00:01:02,345 --> 00:01:04,000  →  00:01:02.345 --> 00:01:04.000
    .replace(/(\d{1,2}:\d{2}:\d{2}),(\d{3})/g, "$1.$2")
    // drop the numeric cue counters on their own line before a timing line
    .replace(/(^|\n)\d+\n(?=\d{1,2}:\d{2}:\d{2}\.\d{3} -->)/g, "$1")
    .trim();
  return "WEBVTT\n\n" + body + "\n";
}

export function isVtt(text: string): boolean {
  return /^﻿?WEBVTT/.test(text);
}

/**
 * Fetch a subtitle file and return a blob: URL with WebVTT content.
 * Note: needs CORS on the subtitle host (logged clearly if it's missing).
 */
export async function loadSubtitleAsVtt(url: string): Promise<string> {
  let text: string;
  try {
    const resp = await fetch(url);
    if (!resp.ok) throw new Error("HTTP " + resp.status);
    text = await resp.text();
  } catch (e) {
    log("Subtitle fetch failed (CORS?): " + String(e), "err");
    throw e;
  }
  const vtt = isVtt(text);
  log("Subtitle format: " + (vtt ? "WebVTT" : /-->/.test(text) ? "SRT (converting)" : "unknown"), "ok");
  const out = vtt ? text : srtToVtt(text);
  return URL.createObjectURL(new Blob([out], { type: "text/vtt" }));
}
