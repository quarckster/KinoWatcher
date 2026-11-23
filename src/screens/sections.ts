// Catalogue sections and their tabs, from the Android app's section matrix
// (docs/reference/android-app.md §1.5, s5/a.java).

import { listItems, listShortcut, type ListResult } from "../api/items";
import type { Params } from "../api/http";
import { t, type Key } from "../i18n";

export type TabId = "all" | "new" | "popular" | "hot" | "4k";

export interface Tab {
  id: TabId;
  /** Translated on each read, so it follows the interface language. */
  readonly title: string;
  load: (page: number) => Promise<ListResult>;
}

export interface Section {
  id: string;
  readonly title: string;
  tabs: Tab[];
}

const TAB_KEYS: { [id in TabId]: Key } = { all: "tab_all", new: "tab_new", popular: "tab_popular", hot: "tab_hot", "4k": "tab_4k" };

function tab(id: TabId, load: (page: number) => Promise<ListResult>): Tab {
  return {
    id,
    get title() {
      return t(TAB_KEYS[id]);
    },
    load,
  };
}

function all(base: Params): Tab {
  return tab("all", (p) => listItems(merge(base, { sort: "updated-" }), p));
}
function shortcut(id: TabId, name: "fresh" | "popular" | "hot", base: Params): Tab {
  return tab(id, (p) => listShortcut(name, base, p));
}
function byViews(base: Params): Tab {
  return tab("popular", (p) => listItems(merge(base, { sort: "views-" }), p));
}
function uhd(base: Params): Tab {
  return tab("4k", (p) => listItems(merge(base, { quality: "4k", sort: "updated-" }), p));
}
function merge(a: Params, b: Params): Params {
  const out: Params = {};
  Object.keys(a).forEach((k) => (out[k] = a[k]));
  Object.keys(b).forEach((k) => (out[k] = b[k]));
  return out;
}

function five(type: string): Tab[] {
  const base = { type };
  return [all(base), shortcut("new", "fresh", base), shortcut("popular", "popular", base), shortcut("hot", "hot", base), uhd(base)];
}
function four(type: string): Tab[] {
  return five(type).slice(0, 4);
}

function section(id: string, key: Key, tabs: Tab[]): Section {
  return {
    id,
    get title() {
      return t(key);
    },
    tabs,
  };
}

export const SECTIONS: Section[] = [
  section("movie", "sec_movie", five("movie")),
  section("serial", "sec_serial", five("serial")),
  section("cartoon", "sec_cartoon", [all({ genre: 23 }), byViews({ genre: 23 })]),
  section("4k", "sec_4k", [all({ quality: "4k" }), byViews({ quality: "4k" })]),
  section("3d", "sec_3d", four("3D")),
  section("concert", "sec_concert", five("concert")),
  section("documovie", "sec_documovie", five("documovie")),
  section("docuserial", "sec_docuserial", four("docuserial")),
  section("tvshow", "sec_tvshow", four("tvshow")),
];
