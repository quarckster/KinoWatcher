// Catalogue sections and their tabs, from the Android app's section matrix
// (docs/reference/android-app.md §1.5, s5/a.java).

import { listItems, listShortcut, type ListResult } from "../api/items";
import type { Params } from "../api/http";

export interface Tab {
  title: string;
  load: (page: number) => Promise<ListResult>;
}

export interface Section {
  id: string;
  title: string;
  tabs: Tab[];
}

function all(base: Params): Tab {
  return { title: "Все", load: (p) => listItems(merge(base, { sort: "updated-" }), p) };
}
function shortcut(title: string, name: "fresh" | "popular" | "hot", base: Params): Tab {
  return { title, load: (p) => listShortcut(name, base, p) };
}
function byViews(base: Params): Tab {
  return { title: "Популярные", load: (p) => listItems(merge(base, { sort: "views-" }), p) };
}
function uhd(base: Params): Tab {
  return { title: "4K", load: (p) => listItems(merge(base, { quality: "4k", sort: "updated-" }), p) };
}
function merge(a: Params, b: Params): Params {
  const out: Params = {};
  Object.keys(a).forEach((k) => (out[k] = a[k]));
  Object.keys(b).forEach((k) => (out[k] = b[k]));
  return out;
}

function five(type: string): Tab[] {
  const base = { type };
  return [all(base), shortcut("Новинки", "fresh", base), shortcut("Популярные", "popular", base), shortcut("Горячие", "hot", base), uhd(base)];
}
function four(type: string): Tab[] {
  return five(type).slice(0, 4);
}

export const SECTIONS: Section[] = [
  { id: "movie", title: "Фильмы", tabs: five("movie") },
  { id: "serial", title: "Сериалы", tabs: five("serial") },
  { id: "cartoon", title: "Мультфильмы", tabs: [all({ genre: 23 }), byViews({ genre: 23 })] },
  { id: "4k", title: "4K", tabs: [all({ quality: "4k" }), byViews({ quality: "4k" })] },
  { id: "3d", title: "3D", tabs: four("3D") },
  { id: "concert", title: "Концерты", tabs: five("concert") },
  { id: "documovie", title: "Док. фильмы", tabs: five("documovie") },
  { id: "docuserial", title: "Док. сериалы", tabs: four("docuserial") },
  { id: "tvshow", title: "ТВ шоу", tabs: four("tvshow") },
];
