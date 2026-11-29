// Settings: player settings stored on this TV, and this TV's server-side
// settings on kino.watch (CDN location, 4K / HEVC / HDR), plus the device
// itself.

import { btn, clear, h } from "../dom";
import { log } from "../log";
import { loadDeviceSettings, renameDevice, saveDeviceSettings, selectedId, EDITABLE_FLAGS, type DeviceSettings } from "../api/device";
import { SPEED_LOCATIONS, testLocation } from "../api/speedtest";
import { SECTIONS } from "./sections";
import { nativeHlsSupported } from "../player/player";
import { serviceKnown } from "../player/service";
import {
  CONTROLS_TIMEOUTS, ENGINES, PLAYER_TOGGLES, QUALITIES, STREAM_TYPES, SUB_BACKGROUNDS, SUB_COLORS, SUB_SIZES,
  START_SCREENS, startScreenSetting, applySubtitleStyle, engineSetting, hiddenSections, qualitySetting, setSectionHidden, setSetting,
  streamTypeSetting, subBackground, subColor, subSize, toggleOn,
} from "../settings";
import { confirmDialog, pickOption, promptDialog } from "../ui/components";
import { candidates, focus } from "../nav/focus";
import { closeLayer, openLayer, push, type Layer, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { choiceRow, setValue, settingRow, toggleRow } from "../ui/rows";
import { getLang, LANGUAGES, setLang, t, type Lang } from "../i18n";
import { load } from "../storage";
import { clearCache } from "../api/client";

export function openSettings(onLogout: () => void): void {
  push(settingsScreen(onLogout));
}

/** Interface language; changing it rebuilds the screens (main.ts). */
function languageRow(): HTMLElement {
  return choiceRow<Lang>(t("set_language"), t("set_language"), LANGUAGES, getLang, (v) => setLang(v));
}

/** Speed test panel: tests each CDN location in turn. */
function openSpeedTest(): void {
  let layer: Layer;
  let cancelled = false;
  const rows = SPEED_LOCATIONS.map((loc) => {
    const value = h("span.set-value", { text: t("speed_waiting") });
    const row = h("div.set-row.readonly", null, h("span.set-text", null, h("span.set-label", { text: t(loc.id === "ams" ? "loc_ams" : "loc_msk") })), value);
    return { loc, row, value };
  });
  const close = btn(t("cancel"), () => closeLayer(layer), "option");
  const el = h(
    "div.layer.panel-layer.right",
    null,
    h("div.panel.speed-panel", null, h("h3.panel-title", { text: t("speedtest") }), h("div.speed-rows", null, rows.map((r) => r.row)), close),
  );
  layer = { el, initial: close, onClose: () => (cancelled = true) };
  openLayer(layer);

  (async () => {
    let best: { name: string; mbps: number } | null = null;
    for (let i = 0; i < rows.length && !cancelled; i++) {
      const r = rows[i];
      r.value.textContent = t("speed_testing");
      try {
        const mbps = await testLocation(r.loc);
        r.value.textContent = t("speed_mbps", { v: mbps.toFixed(1) });
        const name = t(r.loc.id === "ams" ? "loc_ams" : "loc_msk");
        if (!best || mbps > best.mbps) best = { name, mbps };
      } catch (e) {
        r.value.textContent = t("speed_failed");
      }
    }
    if (!cancelled && best) toast(t("speed_best", { loc: best.name }), "info", 6000);
  })();
}

function sectionTitle(text: string, sub = ""): HTMLElement {
  return h("div.set-section", null, h("h2", { text }), sub ? h("p", { text: sub }) : null);
}

function settingsScreen(onLogout: () => void): Screen {
  // ---- player (this TV) ----
  const engineNow = () => engineSetting() || (serviceKnown() ? "service" : nativeHlsSupported() ? "native" : "hlsjs");
  const player: HTMLElement[] = [
    choiceRow(t("player"), t("player"), ENGINES, engineNow, (v) => setSetting("engine", v)),
    choiceRow(t("set_stream_type"), t("set_stream_type"), STREAM_TYPES, streamTypeSetting, (v) => setSetting("stream_type", v)),
    choiceRow(t("set_quality"), t("set_quality"), QUALITIES, qualitySetting, (v) => setSetting("stream_quality", v)),
    choiceRow(t("set_controls_timeout"), t("set_controls_timeout"), CONTROLS_TIMEOUTS, () => String(load("controls_timeout_s") || "3"), (v) =>
      setSetting("controls_timeout_s", v),
    ),
  ];
  PLAYER_TOGGLES.forEach((tg) => player.push(toggleRow(tg.label, tg.sub || "", toggleOn(tg.key), (_r, on) => setSetting(tg.key, on))));

  // ---- subtitles ----
  const subtitles: HTMLElement[] = [
    choiceRow(t("set_sub_size"), t("set_sub_size"), SUB_SIZES, subSize, (v) => (setSetting("sub_size", v), applySubtitleStyle())),
    choiceRow(t("set_sub_color"), t("set_sub_color"), SUB_COLORS, subColor, (v) => (setSetting("sub_color", v), applySubtitleStyle())),
    choiceRow(t("set_sub_bg"), t("set_sub_bg"), SUB_BACKGROUNDS, subBackground, (v) => (setSetting("sub_bg", v), applySubtitleStyle())),
  ];

  // ---- interface ----
  const iface: HTMLElement[] = [
    choiceRow(t("set_start_screen"), t("set_start_screen"), START_SCREENS, startScreenSetting, (v) => setSetting("start_screen", v)),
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
    server.appendChild(settingRow(t("speedtest"), t("speedtest_sub"), "", openSpeedTest));
    if (keep >= 0 && server.children[keep]) focus(server.children[keep] as HTMLElement);

    const nameRow = settingRow(t("device_name"), t("device_name_sub"), s.title || "—", () =>
      promptDialog(t("rename_title"), s.title, (title) =>
        renameDevice(title)
          .then(() => {
            s.title = title;
            setValue(nameRow, title);
            toast(t("renamed"));
          })
          .catch((e) => toast(t("save_failed", { e: String(e) }), "error")),
      ),
    );
    device.appendChild(nameRow);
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
  return {
    el,
    // The list wraps around: up from the first row goes to the last, and down
    // from the last back to the first.
    onKey: (a) => {
      if (a !== "up" && a !== "down") return false;
      const rows = candidates(list);
      const active = document.activeElement as HTMLElement;
      if (rows.length < 2) return false;
      if (a === "up" && active === rows[0]) return focus(rows[rows.length - 1]), true;
      if (a === "down" && active === rows[rows.length - 1]) return focus(rows[0]), true;
      return false;
    },
  };
}
