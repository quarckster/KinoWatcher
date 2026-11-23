// Settings, modelled on the Android app's (docs/reference/android-app.md §4.5):
// player settings stored on this TV, and this TV's server-side settings on
// kino.watch (CDN location, 4K / HEVC / HDR), plus the device itself.

import { clear, h } from "../dom";
import { log } from "../log";
import { loadDeviceSettings, saveDeviceSettings, selectedId, EDITABLE_FLAGS, type DeviceSettings } from "../api/device";
import { nativeHlsSupported } from "../player/player";
import {
  ENGINES, PLAYER_TOGGLES, QUALITIES, STREAM_TYPES, engineSetting, qualitySetting, setSetting, streamTypeSetting, toggleOn,
  type Choice,
} from "../settings";
import { confirmDialog, pickOption } from "../ui/components";
import { focus } from "../nav/focus";
import { push, type Screen } from "../ui/router";
import { toast } from "../ui/toast";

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
    setValue(row, state ? "Вкл" : "Выкл");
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

function sectionTitle(text: string, sub = ""): HTMLElement {
  return h("div.set-section", null, h("h2", { text }), sub ? h("p", { text: sub }) : null);
}

function settingsScreen(onLogout: () => void): Screen {
  // ---- player (this TV) ----
  const engineNow = () => engineSetting() || (nativeHlsSupported() ? "native" : "hlsjs");
  const player: HTMLElement[] = [
    choiceRow("Плеер", "Плеер", ENGINES, engineNow, (v) => setSetting("engine", v)),
    choiceRow("Тип потока", "Тип потока", STREAM_TYPES, streamTypeSetting, (v) => setSetting("stream_type", v)),
    choiceRow("Качество по умолчанию", "Качество по умолчанию", QUALITIES, qualitySetting, (v) => setSetting("stream_quality", v)),
  ];
  PLAYER_TOGGLES.forEach((t) => player.push(toggleRow(t.label, t.sub || "", toggleOn(t.key), (_r, on) => setSetting(t.key, on))));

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
        .then(() => toast("Сохранено. Новые настройки применятся к видео в течение минуты"))
        .catch((e) => {
          log("device settings: " + e, "err");
          undo();
          renderServer();
          toast("Не удалось сохранить: " + e, "error");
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
      const row = settingRow("Сервер (CDN)", "откуда загружается видео", labelOf(selectedId(s, "serverLocation")), () => {
        const cur = selectedId(s, "serverLocation");
        const opts = loc.options.map((o) => ({ label: o.label, sub: o.description, value: o.id }));
        pickOption("Сервер", opts, loc.options.map((o) => o.id).indexOf(cur as number), (id) => {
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

    device.appendChild(settingRow("Название", "так телевизор виден в списке устройств на kino.watch", s.title || "—", () => {}, "readonly"));
    device.appendChild(
      settingRow("Отвязать телевизор", "выйти из аккаунта на этом ТВ", "", () => confirmDialog("Отвязать телевизор от аккаунта kino.watch?", "Отвязать", onLogout), "danger"),
    );
  };

  const loadServer = () => {
    clear(server);
    server.appendChild(h("div.status", { text: "Загружаем настройки устройства…" }));
    loadDeviceSettings()
      .then((s) => {
        settings = s;
        log("device " + s.deviceId + " settings: " + Object.keys(s.flags).concat(Object.keys(s.lists)).join(", "), "ok");
        renderServer();
      })
      .catch((e) => {
        log("device/info: " + e, "err");
        clear(server);
        server.appendChild(settingRow("Не удалось загрузить настройки", String(e), "Повторить", loadServer));
      });
  };

  const list = h(
    "div.track.page-track.settings-track",
    { "data-scroll": "v", "data-line": "240" },
    h("h1.section-title", { text: "Настройки", "data-scroll-top": "" }),
    sectionTitle("Плеер", "Хранится на этом телевизоре"),
    h("div.set-group", null, player),
    sectionTitle("Сервер kino.watch", "Настройки этого телевизора в аккаунте: от них зависят ссылки на видео"),
    server,
    sectionTitle("Устройство"),
    device,
  );
  const el = h("div.screen.settings", null, h("div.page-viewport", null, list));
  loadServer();
  return { el };
}
