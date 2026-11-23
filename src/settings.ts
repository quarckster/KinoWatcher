// Settings stored on this TV (localStorage), modelled on the Android app's
// player preferences (docs/reference/android-app.md §4.5). Keys are the ones
// the player already used, so earlier choices carry over.

import { DEFAULT_QUALITY, DEFAULT_STREAM_TYPE, type StreamType } from "./config";
import { load, save } from "./storage";
import type { Engine } from "./player/player";
import { t } from "./i18n";

export interface Choice<T extends string> {
  value: T;
  label: string;
  sub?: string;
}

export const ENGINES: Choice<Engine>[] = [
  { value: "native", get label() { return t("engine_native"); }, get sub() { return t("engine_native_sub"); } },
  { value: "hlsjs", label: "hls.js", get sub() { return t("engine_hlsjs_sub"); } },
];

export const STREAM_TYPES: Choice<StreamType>[] = [
  { value: "hls4", label: "HLS4", get sub() { return t("stream_hls4_sub"); } },
  { value: "hls2", label: "HLS2", get sub() { return t("stream_hls2_sub"); } },
  { value: "hls", label: "HLS", get sub() { return t("stream_hls_sub"); } },
];

export const QUALITIES: Choice<string>[] = [
  { value: "best", get label() { return t("quality_best"); } },
  { value: "2160p", label: "2160p (4K)" },
  { value: "1080p", label: "1080p" },
  { value: "720p", label: "720p" },
  { value: "480p", label: "480p" },
];

/** null = not chosen yet (the player picks native when the TV supports HLS). */
export function engineSetting(): Engine | null {
  const v = load("engine");
  return v === "native" || v === "hlsjs" ? v : null;
}

export function streamTypeSetting(): StreamType {
  const v = load("stream_type");
  return STREAM_TYPES.some((c) => c.value === v) ? (v as StreamType) : DEFAULT_STREAM_TYPE;
}

export function qualitySetting(): string {
  const v = load("stream_quality");
  return QUALITIES.some((c) => c.value === v) ? (v as string) : DEFAULT_QUALITY;
}

/** Height cap for a quality setting ("1080p" → 1080), 0 for "best". */
export function qualityHeight(q: string): number {
  return parseInt(q, 10) || 0;
}

export interface Toggle {
  key: string;
  label: string;
  sub?: string;
  /** Value when never set. */
  def: boolean;
}

export const PLAYER_TOGGLES: Toggle[] = [
  { key: "next_episode", get label() { return t("set_next_episode"); }, def: true },
  { key: "skip_intro", get label() { return t("set_skip_intro"); }, get sub() { return t("set_skip_intro_sub"); }, def: true },
  { key: "ac3_default", get label() { return t("set_ac3"); }, get sub() { return t("set_ac3_sub"); }, def: false },
  { key: "remaining_time", get label() { return t("set_remaining"); }, get sub() { return t("set_remaining_sub"); }, def: false },
];

export function toggleOn(key: string): boolean {
  const t = PLAYER_TOGGLES.filter((x) => x.key === key)[0];
  const v = load(key);
  return v === null ? (t ? t.def : false) : v === "1";
}

export function setSetting(key: string, value: string | boolean): void {
  save(key, typeof value === "boolean" ? (value ? "1" : "0") : value);
}
