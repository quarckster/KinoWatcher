// Side menu: opened with LEFT at the left edge or
// the ☰ button; RIGHT or Back closes it.

import { btn, h } from "../dom";
import { APP_VERSION } from "../config";
import { closeLayer, openLayer, setMenuOpener, type Layer } from "../ui/router";
import { wrapAround } from "../nav/focus";
import { confirmDialog } from "../ui/components";
import { SECTIONS } from "./sections";
import { brand } from "../ui/brand";
import { openSearch } from "./search";
import { openBookmarks, openHistory, openWatching } from "./library";
import { openFilter } from "./filter";
import { openCollections, openTv } from "./catalog";
import { openSettings } from "./settings";
import { hiddenSections } from "../settings";
import { t } from "../i18n";

export interface MenuActions {
  home: () => void;
  section: (id: string) => void;
  logout: () => void;
  /** Which entry is current ("home" or a section id). */
  currentId: () => string;
}

export function initMenu(actions: MenuActions): void {
  setMenuOpener(() => openMenu(actions));
}

export function openMenu(actions: MenuActions): void {
  let layer: Layer;
  const cur = actions.currentId();
  const go = (fn: () => void) => () => {
    closeLayer(layer);
    fn();
  };
  const entry = (id: string, label: string, fn: () => void) => btn(label, go(fn), "nav-item" + (id === cur ? " current" : ""));

  const items: HTMLElement[] = [
    entry("home", t("nav_home"), actions.home),
    entry("search", t("nav_search"), openSearch),
    entry("filter", t("nav_filter"), () => openFilter()),
    // The user's lists.
    entry("watching", t("nav_watching"), openWatching),
    entry("history", t("nav_history"), openHistory),
    entry("bookmarks", t("nav_bookmarks"), openBookmarks),
  ];
  const hidden = hiddenSections(); // Settings → Sections
  SECTIONS.filter((s) => hidden.indexOf(s.id) === -1).forEach((s) => items.push(entry(s.id, s.title, () => actions.section(s.id))));
  // Collections and TV.
  items.push(entry("collections", t("nav_collections"), openCollections), entry("tv", t("nav_tv"), openTv));
  const settings = entry("settings", t("nav_settings"), () => openSettings(actions.logout));
  const logout = btn(t("sign_out"), () => confirmDialog(t("unlink_confirm"), t("sign_out"), actions.logout), "nav-item minor");

  // The version ends the list, so it scrolls with it instead of covering a row.
  const version = h("div.version", { text: "KinoWatcher " + APP_VERSION });
  const list = h("div.track.nav-list", { "data-scroll": "v", "data-line": "320" }, items, h("div.nav-sep"), settings, logout, version);
  const el = h(
    "div.layer.menu-layer",
    { onclick: (e: Event) => e.target === el && closeLayer(layer) },
    h(
      "nav.drawer",
      null,
      brand(),
      h("div.nav-viewport", null, list),
    ),
  );
  const currentItem = items.filter((i) => i.classList.contains("current"))[0];
  layer = {
    el,
    initial: currentItem || items[0],
    onKey: (a) => {
      if (a === "right") {
        closeLayer(layer);
        return true;
      }
      if (wrapAround(list, a)) return true;
      return a === "left"; // swallow: nothing further left
    },
  };
  openLayer(layer);
}
