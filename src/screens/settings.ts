// Settings, modelled on the Android app's (docs/reference/android-app.md §4.5):
// player settings stored on this TV, and this TV's server-side settings on
// kino.watch (CDN location, 4K / HEVC / HDR), plus the device itself.

import { clear, h } from "../dom";
import { log } from "../log";
import { loadDeviceSettings, saveDeviceSettings, selectedId, EDITABLE_FLAGS, type DeviceSettings } from "../api/device";
import { SECTIONS } from "./sections";
import { nativeHlsSupported } from "../player/player";
import {
  ACCENTS, CONTROLS_TIMEOUTS, ENGINES, PLAYER_TOGGLES, QUALITIES, STREAM_TYPES, SUB_BACKGROUNDS, SUB_COLORS, SUB_SIZES,
  accentSetting, applyAccent, applySubtitleStyle, engineSetting, hiddenSections, qualitySetting, setSectionHidden, setSetting,
  streamTypeSetting, subBackground, subColor, subSize, toggleOn,
  type Choice,
} from "../settings";
import { confirmDialog, pickOption } from "../ui/components";
import { focus } from "../nav/focus";
import { push, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { getLang, LANGUAGES, setLang, t, type Lang } from "../i18n";
import { load } from "../storage";
import { clearCache } from "../api/client";

export function openSettings(onLogout: () => void): void {
  push(settingsScreen(onLogout));
}

/** A settings row: label (+ description) on the left, value on the right. */
function settingRow(label: string, sub: string, value: string, onClick: () => void, cls = ""): HTMLElement {
  const v = h("span.set-value", { text: value });
  const row = h(
    "button.focusable.set-row" + (cls ? "." + cls : ""),
    { onclick: onClick },
    h("span.set-text", null, h("span.set-label", { text: label }), sub ? h("span.set-sub", { text: sub }) : null),
    v,
  );
  (row as any)._value = v;
  return row;
}

function setValue(row: HTMLElement, text: string): void {
  ((row as any)._value as HTMLElement).textContent = text;
}

function toggleRow(label: string, sub: string, on: boolean, onFlip: (row: HTMLElement, on: boolean) => void): HTMLElement {
  let state = on;
  const row = settingRow(label, sub, "", () => {
    state = !state;
    paint();
    onFlip(row, state);
  }, "toggle");
  const paint = () => {
    row.classList.toggle("on", state);
    setValue(row, state ? t("on") : t("off"));
  };
  (row as any)._set = (v: boolean) => {
    state = v;
    paint();
  };
  paint();
  return row;
}

function choiceRow<T extends string>(label: string, title: string, choices: Choice<T>[], current: () => T, onPick: (v: T) => void): HTMLElement {
  const labelOf = (v: T) => (choices.filter((c) => c.value === v)[0] || { label: v }).label;
  const row = settingRow(label, "", labelOf(current()), () => {
    const cur = current();
    pickOption(title, choices.map((c) => ({ label: c.label, sub: c.sub, value: c.value })), choices.map((c) => c.value).indexOf(cur), (v) => {
      onPick(v);
      setValue(row, labelOf(v));
    });
  });
  return row;
}

/** Interface language; changing it rebuilds the screens (main.ts). */
function languageRow(): HTMLElement {
  return choiceRow<Lang>(t("set_language"), t("set_language"), LANGUAGES, getLang, (v) => setLang(v));
}

function sectionTitle(text: string, sub = ""): HTMLElement {
  return h("div.set-section", null, h("h2", { text }), sub ? h("p", { text: sub }) : null);
}

function settingsScreen(onLogout: () => void): Screen {
  // ---- player (this TV) ----
  const engineNow = () => engineSetting() || (nativeHlsSupported() ? "native" : "hlsjs");
  const player: HTMLElement[] = [
    choiceRow(t("player"), t("player"), ENGINES, engineNow, (v) => setSetting("engine", v)),
    choiceRow(t("set_stream_type"), t("set_stream_type"), STREAM_TYPES, streamTypeSetting, (v) => setSetting("stream_type", v)),
    choiceRow(t("set_quality"), t("set_quality"), QUALITIES, qualitySetting, (v) => setSetting("stream_quality", v)),
    choiceRow(t("set_controls_timeout"), t("set_controls_timeout"), CONTROLS_TIMEOUTS, () => String(load("controls_timeout_s") || "3"), (v) =>
      setSetting("controls_timeout_s", v),
    ),
  ];
  PLAYER_TOGGLES.forEach((tg) => player.push(toggleRow(tg.label, tg.sub || "", toggleOn(tg.key), (_r, on) => setSetting(tg.key, on))));

  // ---- subtitles (Android app's subtitle look) ----
  const subtitles: HTMLElement[] = [
    choiceRow(t("set_sub_size"), t("set_sub_size"), SUB_SIZES, subSize, (v) => (setSetting("sub_size", v), applySubtitleStyle())),
    choiceRow(t("set_sub_color"), t("set_sub_color"), SUB_COLORS, subColor, (v) => (setSetting("sub_color", v), applySubtitleStyle())),
    choiceRow(t("set_sub_bg"), t("set_sub_bg"), SUB_BACKGROUNDS, subBackground, (v) => (setSetting("sub_bg", v), applySubtitleStyle())),
  ];

  // ---- interface ----
  const iface: HTMLElement[] = [
    choiceRow(t("set_accent"), t("set_accent"), ACCENTS, accentSetting, (v) => (setSetting("accent_color", v), applyAccent())),
    toggleRow(t("set_hide_anime"), t("set_hide_anime_sub"), toggleOn("hide_anime"), (_r, on) => {
      setSetting("hide_anime", on);
      clearCache();
    }),
  ];
  const hidden = hiddenSections();
  const sections = SECTIONS.map((sec) => toggleRow(sec.title, "", hidden.indexOf(sec.id) === -1, (_r, on) => setSectionHidden(sec.id, !on)));

  // ---- server (kino.watch, for this TV) ----
  const server = h("div.set-group");
  const device = h("div.set-group");
  let settings: DeviceSettings | null = null;
  let saving: Promise<void> = Promise.resolve();

  /** Apply `change`, save; on failure undo it and repaint. */
  const saveChange = (change: (s: DeviceSettings) => () => void) => {
    if (!settings) return;
    const s = settings;
    const undo = change(s);
    saving = saving.then(() =>
      saveDeviceSettings(s)
        .then(() => toast(t("saved_server")))
        .catch((e) => {
          log("device settings: " + e, "err");
          undo();
          renderServer();
          toast(t("save_failed", { e: String(e) }), "error");
        }),
    );
  };

  const renderServer = () => {
    const keep = document.activeElement && server.contains(document.activeElement) ? Array.prototype.indexOf.call(server.children, document.activeElement) : -1;
    clear(server);
    clear(device);
    const s = settings;
    if (!s) return;
    const loc = s.lists.serverLocation;
    if (loc) {
      const labelOf = (id: number | null) => {
        const o = loc.options.filter((x) => x.id === id)[0];
        return o ? o.label : "—";
      };
      const row = settingRow(t("server_cdn"), t("server_cdn_sub"), labelOf(selectedId(s, "serverLocation")), () => {
        const cur = selectedId(s, "serverLocation");
        const opts = loc.options.map((o) => ({ label: o.label, sub: o.description, value: o.id }));
        pickOption(t("server"), opts, loc.options.map((o) => o.id).indexOf(cur as number), (id) => {
          if (id === cur) return;
          saveChange((st) => {
            const before = cur;
            st.lists.serverLocation.options.forEach((o) => (o.selected = o.id === id));
            setValue(row, labelOf(id));
            return () => st.lists.serverLocation.options.forEach((o) => (o.selected = o.id === before));
          });
        });
      });
      server.appendChild(row);
    }
    EDITABLE_FLAGS.forEach((f) => {
      const flag = s.flags[f.key];
      if (!flag) return;
      server.appendChild(
        toggleRow(f.label, f.sub, flag.on, (r, on) =>
          saveChange((st) => {
            st.flags[f.key].on = on;
            return () => {
              st.flags[f.key].on = !on;
              (r as any)._set(!on);
            };
          }),
        ),
      );
    });
    if (keep >= 0 && server.children[keep]) focus(server.children[keep] as HTMLElement);

    device.appendChild(settingRow(t("device_name"), t("device_name_sub"), s.title || "—", () => {}, "readonly"));
    device.appendChild(
      settingRow(t("unlink_tv"), t("unlink_tv_sub"), "", () => confirmDialog(t("unlink_confirm"), t("unlink"), onLogout), "danger"),
    );
  };

  const loadServer = () => {
    clear(server);
    server.appendChild(h("div.status", { text: t("device_loading") }));
    loadDeviceSettings()
      .then((s) => {
        settings = s;
        log("device " + s.deviceId + " settings: " + Object.keys(s.flags).concat(Object.keys(s.lists)).join(", "), "ok");
        renderServer();
      })
      .catch((e) => {
        log("device/info: " + e, "err");
        clear(server);
        server.appendChild(settingRow(t("device_load_failed"), String(e), t("retry"), loadServer));
      });
  };

  const list = h(
    "div.track.page-track.settings-track",
    { "data-scroll": "v", "data-line": "240" },
    h("h1.section-title", { text: t("settings"), "data-scroll-top": "" }),
    h("div.set-group.set-lang", null, languageRow()),
    sectionTitle(t("set_interface_section")),
    h("div.set-group", null, iface),
    sectionTitle(t("set_sections_section"), t("set_sections_section_sub")),
    h("div.set-group", null, sections),
    sectionTitle(t("set_player_section"), t("set_player_section_sub")),
    h("div.set-group", null, player),
    sectionTitle(t("set_subs_section"), t("set_subs_section_sub")),
    h("div.set-group", null, subtitles),
    sectionTitle(t("set_server_section"), t("set_server_section_sub")),
    server,
    sectionTitle(t("set_device_section")),
    device,
  );
  const el = h("div.screen.settings", null, h("div.page-viewport", null, list));
  loadServer();
  return { el };
}
