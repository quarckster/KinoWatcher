// This TV's server-side settings on kino.watch (GET device/info,
// POST device/{id}/settings), as in the Android app's Settings → "Сервер",
// "4K", "HEVC" (docs/reference/api.md §7). They decide which CDN location
// and which renditions the API puts into stream links. The server applies
// changes "within a minute".

import { log } from "../log";
import { api } from "./client";
import { DEVICE_INFO } from "../config";
import { save } from "../storage";
import type { Params } from "./http";
import { t } from "../i18n";

export interface ListOption {
  id: number;
  label: string;
  description: string;
  selected: boolean;
}

export interface DeviceSettings {
  deviceId: number;
  title: string;
  /** Checkbox settings: key → {label, on}. */
  flags: { [key: string]: { label: string; on: boolean } };
  /** List settings: key → {label, options}. */
  lists: { [key: string]: { label: string; options: ListOption[] } };
}

/** Checkboxes the user can change, in display order (others are sent back unchanged). */
export const EDITABLE_FLAGS: { key: string; label: string; sub: string }[] = [
  { key: "support4k", label: "4K (UHD)", get sub() { return t("flag_4k_sub"); } },
  { key: "supportHevc", label: "HEVC (H.265)", get sub() { return t("flag_hevc_sub"); } },
  { key: "supportHdr", label: "HDR", get sub() { return t("flag_hdr_sub"); } },
];

export async function loadDeviceSettings(): Promise<DeviceSettings> {
  const d = (await api.get("device/info")).device || {};
  const raw = d.settings || {};
  const out: DeviceSettings = { deviceId: Number(d.id) || 0, title: String(d.title || ""), flags: {}, lists: {} };
  Object.keys(raw).forEach((k) => {
    const s = raw[k] || {};
    if (s.type === "list" && Array.isArray(s.value)) {
      out.lists[k] = {
        label: String(s.label || k),
        options: s.value.map((o: any) => ({
          id: Number(o.id),
          label: String(o.label || o.id),
          description: String(o.description || ""),
          selected: !!o.selected && o.selected !== "0",
        })),
      };
    } else {
      out.flags[k] = { label: String(s.label || k), on: !!Number(s.value) || s.value === true };
    }
  });
  if (!out.deviceId) throw new Error("device/info: no device id");
  return out;
}

export function selectedId(s: DeviceSettings, list: string): number | null {
  const l = s.lists[list];
  const o = l && l.options.filter((x) => x.selected)[0];
  return o ? o.id : null;
}

/**
 * Save with every field's current value (the Android app sends all of them
 * as a form; a JSON body would need a CORS preflight). Like the Android app,
 * always ask for HLS4 playlists.
 */
export async function saveDeviceSettings(s: DeviceSettings): Promise<void> {
  const form: Params = {};
  Object.keys(s.flags).forEach((k) => (form[k] = s.flags[k].on ? 1 : 0));
  Object.keys(s.lists).forEach((k) => {
    const id = selectedId(s, k);
    if (id !== null) form[k] = id;
  });
  const hls4 = s.lists.streamingType && s.lists.streamingType.options.filter((o) => /hls4/i.test(o.label))[0];
  if (hls4) form.streamingType = hls4.id;
  log("device/" + s.deviceId + "/settings ← " + JSON.stringify(form));
  await api.post("device/" + s.deviceId + "/settings", form);
}

/**
 * Rename this TV in the account. Like the Android app, by sending
 * device/notify with the new title; it is remembered so the notify sent on
 * every launch keeps it.
 */
export async function renameDevice(title: string): Promise<void> {
  await api.post("device/notify", { title, hardware: DEVICE_INFO.hardware, software: DEVICE_INFO.software });
  save("device_title", title);
}
