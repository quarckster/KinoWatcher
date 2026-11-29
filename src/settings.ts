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
  { value: "service", get label() { return t("engine_service"); }, get sub() { return t("engine_service_sub"); } },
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

/** null = not chosen yet (the player picks the native player when it can run here). */
export function engineSetting(): Engine | null {
  const v = load("engine");
  return v === "native" || v === "hlsjs" || v === "service" ? v : null;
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
  { key: "seamless_dubs", get label() { return t("set_seamless_dubs"); }, get sub() { return t("set_seamless_dubs_sub"); }, def: true },
  { key: "remaining_time", get label() { return t("set_remaining"); }, get sub() { return t("set_remaining_sub"); }, def: false },
  // From the Android app's player settings (stop_on_click, skip_intro_button,
  // random_episode_button, statistic_always).
  { key: "stop_on_click", get label() { return t("set_ok_pause"); }, get sub() { return t("set_ok_pause_sub"); }, def: false },
  { key: "skip_intro_button", get label() { return t("set_skip_button"); }, get sub() { return t("set_skip_button_sub"); }, def: true },
  { key: "random_episode_button", get label() { return t("set_random_button"); }, get sub() { return t("set_random_button_sub"); }, def: true },
  { key: "statistic_always", get label() { return t("set_stats"); }, get sub() { return t("set_stats_sub"); }, def: false },
];

/** Toggles outside the player group, with their defaults. */
const OTHER_TOGGLES: { [key: string]: boolean } = { hide_anime: false };

export function toggleOn(key: string): boolean {
  const tg = PLAYER_TOGGLES.filter((x) => x.key === key)[0];
  const v = load(key);
  if (v !== null) return v === "1";
  return tg ? tg.def : !!OTHER_TOGGLES[key];
}

// ---- player controls ----

/** Android app: controls_timeout_s, 2–20 s or never (0). */
export const CONTROLS_TIMEOUTS: Choice<string>[] = ["2", "3", "4", "5", "7", "10", "15", "20", "0"].map((v) => ({
  value: v,
  get label() {
    return v === "0" ? t("timeout_never") : t("seconds_n", { n: v });
  },
}));

/** Milliseconds, or 0 for "never hide". */
export function controlsTimeoutMs(): number {
  const v = load("controls_timeout_s");
  const s = v !== null && CONTROLS_TIMEOUTS.some((c) => c.value === v) ? Number(v) : 3;
  return s * 1000;
}

// ---- subtitle appearance (Android app's subtitle look editor) ----

export const SUB_SIZES: Choice<string>[] = [
  { value: "38", get label() { return t("sub_size_s"); } },
  { value: "46", get label() { return t("sub_size_m"); } },
  { value: "58", get label() { return t("sub_size_l"); } },
  { value: "72", get label() { return t("sub_size_xl"); } },
];

export const SUB_COLORS: Choice<string>[] = [
  { value: "#ffffff", get label() { return t("color_white"); } },
  { value: "#ffeb3b", get label() { return t("color_yellow"); } },
  { value: "#69f0ae", get label() { return t("color_green"); } },
  { value: "#4dd0e1", get label() { return t("color_cyan"); } },
];

export const SUB_BACKGROUNDS: Choice<string>[] = [
  { value: "none", get label() { return t("bg_none"); } },
  { value: "half", get label() { return t("bg_half"); } },
  { value: "solid", get label() { return t("bg_solid"); } },
];

function choice(key: string, list: Choice<string>[], def: string): string {
  const v = load(key);
  return v !== null && list.some((c) => c.value === v) ? v : def;
}

export const subSize = () => choice("sub_size", SUB_SIZES, "46");
export const subColor = () => choice("sub_color", SUB_COLORS, "#ffffff");
export const subBackground = () => choice("sub_bg", SUB_BACKGROUNDS, "half");

/** Apply the subtitle look to every <video> via a ::cue rule, and to the native player's overlay. */
export function applySubtitleStyle(): void {
  const bg = { none: "transparent", half: "rgba(0, 0, 0, 0.55)", solid: "#000000" }[subBackground() as "none" | "half" | "solid"];
  const shadow = subBackground() === "none" ? "text-shadow: 0 0 6px #000, 0 2px 3px #000;" : "";
  let el = document.getElementById("sub-style");
  if (!el) {
    el = document.createElement("style");
    el.id = "sub-style";
    document.head.appendChild(el);
  }
  const look = "font-size: " + subSize() + "px; color: " + subColor() + "; background-color: " + bg + "; " + shadow;
  el.textContent = "video::cue { " + look + " } .sub-overlay span { " + look + " }";
}

// ---- interface ----

/** Accent colours: the site's green (default) and the Android app's options. */
export const ACCENTS: (Choice<string> & { accent: string; on: string })[] = [
  { value: "green", accent: "#2ac07f", on: "#0d1a14", get label() { return t("accent_green"); } },
  { value: "yellow", accent: "#ffc800", on: "#111111", get label() { return t("accent_yellow"); } },
  { value: "gray", accent: "#e0e0e0", on: "#111111", get label() { return t("accent_gray"); } },
  { value: "blue", accent: "#2b5278", on: "#ffffff", get label() { return t("accent_blue"); } },
];

export const accentSetting = () => choice("accent_color", ACCENTS, "green");

/** Screen opened at launch, on top of Home (Android app: start_activity). */
export const START_SCREENS: Choice<string>[] = [
  { value: "home", get label() { return t("nav_home"); } },
  { value: "watching", get label() { return t("nav_watching"); } },
  { value: "history", get label() { return t("nav_history"); } },
  { value: "bookmarks", get label() { return t("nav_bookmarks"); } },
];

export const startScreenSetting = () => choice("start_screen", START_SCREENS, "home");

export function applyAccent(): void {
  const a = ACCENTS.filter((x) => x.value === accentSetting())[0];
  const root = document.documentElement.style;
  root.setProperty("--accent", a.accent);
  root.setProperty("--on-accent", a.on);
  root.setProperty("--on-accent-row", a.on);
}

/** Sections hidden from the menu and the home screen (Android app: menu_items). */
export function hiddenSections(): string[] {
  try {
    const v = JSON.parse(load("hidden_sections") || "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch (e) {
    return [];
  }
}

export function setSectionHidden(id: string, hidden: boolean): void {
  const list = hiddenSections().filter((x) => x !== id);
  if (hidden) list.push(id);
  save("hidden_sections", JSON.stringify(list));
}

/** Android app: "anime" — hide genre 25 from lists. */
export const ANIME_GENRE = 25;

export function setSetting(key: string, value: string | boolean): void {
  save(key, typeof value === "boolean" ? (value ? "1" : "0") : value);
}
