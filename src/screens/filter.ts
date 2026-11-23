// Filter, modelled on the Android app's FilterActivity: type, genres,
// countries, years, minimum ratings, series status, 4K and sort order, then
// a results grid. The last filter is remembered.

import { h } from "../dom";
import { log } from "../log";
import { t, type Key } from "../i18n";
import { load, save } from "../storage";
import { listItems } from "../api/items";
import { countries, genres, type Named } from "../api/catalog";
import type { Params } from "../api/http";
import type { Choice } from "../settings";
import { pickMany, pill, posterCard } from "../ui/components";
import { choiceRow, setValue, settingRow, toggleRow } from "../ui/rows";
import { push, replace, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { gridScreen } from "./grid";
import { openItem } from "./item";

export interface FilterState {
  type: string; // "" = any
  genres: number[];
  countries: number[];
  years: string; // preset id, "" = any
  kp: string; // minimum rating, "" = any
  imdb: string;
  status: string; // "" | "finished" | "ongoing"
  uhd: boolean;
  sort: string;
}

const DEFAULTS: FilterState = { type: "", genres: [], countries: [], years: "", kp: "", imdb: "", status: "", uhd: false, sort: "updated" };

function savedFilter(): FilterState {
  try {
    const v = JSON.parse(load("filter") || "null");
    if (v && typeof v === "object") return merge(DEFAULTS, v);
  } catch (e) {
    // ignore a broken entry
  }
  return merge(DEFAULTS, {});
}

function merge(a: FilterState, b: Partial<FilterState>): FilterState {
  const out: any = {};
  Object.keys(a).forEach((k) => (out[k] = (b as any)[k] !== undefined ? (b as any)[k] : (a as any)[k]));
  out.genres = out.genres.slice();
  out.countries = out.countries.slice();
  return out;
}

function choices(list: [string, Key | string][]): Choice<string>[] {
  return list.map(([value, key]) => ({
    value,
    get label() {
      return key.indexOf(" ") !== -1 || /^\d/.test(key) ? key : t(key as Key);
    },
  }));
}

const TYPES = choices([
  ["", "f_any"], ["movie", "sec_movie"], ["serial", "sec_serial"], ["3D", "sec_3d"], ["concert", "sec_concert"],
  ["documovie", "sec_documovie"], ["docuserial", "sec_docuserial"], ["tvshow", "sec_tvshow"],
]);

/** Year presets → API conditions (TV-friendly instead of two year pickers). */
const YEAR_PRESETS: { value: string; label: () => string; cond: string[] }[] = [
  { value: "", label: () => t("f_any"), cond: [] },
  { value: "2020", label: () => t("f_years_from", { y: 2020 }), cond: ["year>=2020"] },
  { value: "2010", label: () => "2010–2019", cond: ["year>=2010", "year<=2019"] },
  { value: "2000", label: () => "2000–2009", cond: ["year>=2000", "year<=2009"] },
  { value: "1990", label: () => "1990–1999", cond: ["year>=1990", "year<=1999"] },
  { value: "1980", label: () => "1980–1989", cond: ["year>=1980", "year<=1989"] },
  { value: "old", label: () => t("f_years_before", { y: 1980 }), cond: ["year<1980"] },
];
const YEARS: Choice<string>[] = YEAR_PRESETS.map((p) => ({ value: p.value, get label() { return p.label(); } }));

const RATINGS = choices([["", "f_any"], ["5", "5+"], ["6", "6+"], ["7", "7+"], ["8", "8+"], ["9", "9+"]]);
const STATUSES = choices([["", "f_any"], ["finished", "finished"], ["ongoing", "ongoing"]]);
const SORTS = choices([
  ["updated", "sort_updated"], ["created", "sort_created"], ["year", "sort_year"], ["rating", "sort_rating"],
  ["kinopoisk_rating", "sort_kp"], ["imdb_rating", "sort_imdb"], ["views", "sort_views"], ["watchers", "sort_watchers"],
]);

/** The /v1/items parameters for a filter. */
export function filterParams(f: FilterState): Params {
  const p: Params = { sort: f.sort + "-" };
  const cond: string[] = [];
  if (f.type) p.type = f.type;
  if (f.genres.length) p.genre = f.genres.join(",");
  if (f.countries.length) p.country = f.countries.join(",");
  const y = YEAR_PRESETS.filter((x) => x.value === f.years)[0];
  if (y) y.cond.forEach((c) => cond.push(c));
  if (f.kp) cond.push("kinopoisk_rating>=" + f.kp);
  if (f.imdb) cond.push("imdb_rating>=" + f.imdb);
  if (cond.length) p.conditions = cond;
  if (f.status) p.finished = f.status === "finished" ? 1 : 0;
  if (f.uhd) p.quality = "4k";
  return p;
}

/** "Драма, Триллер +2" or "Any". */
function namesLabel(ids: number[], list: Named[] | null): string {
  if (!ids.length) return t("f_any");
  const names = list ? ids.map((id) => (list.filter((x) => x.id === id)[0] || { title: "#" + id }).title) : ids.map(String);
  return names.slice(0, 2).join(", ") + (names.length > 2 ? " " + t("f_more", { n: names.length - 2 }) : "");
}

/** Open the filter; `preset` (from a catalogue section) starts a fresh filter. */
export function openFilter(preset?: Partial<FilterState>): void {
  push(filterScreen(preset ? merge(DEFAULTS, preset) : savedFilter()));
}

function filterScreen(f: FilterState): Screen {
  let genreList: Named[] | null = null;
  let countryList: Named[] | null = null;
  const remember = () => save("filter", JSON.stringify(f));

  const genresRow = settingRow(t("f_genres"), "", namesLabel(f.genres, null), () =>
    genres(f.type || undefined)
      .then((list) => {
        genreList = list;
        pickMany(t("f_genres"), list.map((g) => ({ label: g.title, value: g.id })), f.genres, (ids) => {
          f.genres = ids;
          setValue(genresRow, namesLabel(ids, genreList));
          remember();
        });
      })
      .catch((e) => toast(t("error_x", { e: String(e) }), "error")),
  );
  const countriesRow = settingRow(t("f_countries"), "", namesLabel(f.countries, null), () =>
    countries()
      .then((list) => {
        countryList = list;
        pickMany(t("f_countries"), list.map((c) => ({ label: c.title, value: c.id })), f.countries, (ids) => {
          f.countries = ids;
          setValue(countriesRow, namesLabel(ids, countryList));
          remember();
        });
      })
      .catch((e) => toast(t("error_x", { e: String(e) }), "error")),
  );
  // Show genre / country names instead of ids once the lists are known.
  if (f.genres.length) genres(f.type || undefined).then((l) => ((genreList = l), setValue(genresRow, namesLabel(f.genres, l)))).catch(() => {});
  if (f.countries.length) countries().then((l) => ((countryList = l), setValue(countriesRow, namesLabel(f.countries, l)))).catch(() => {});

  const set = <K extends keyof FilterState>(k: K) => (v: FilterState[K]) => {
    f[k] = v;
    remember();
  };
  const rows: HTMLElement[] = [
    choiceRow(t("f_type"), t("f_type"), TYPES, () => f.type, (v) => {
      // Genres are per content type: start over when the type changes.
      if (v !== f.type) {
        f.genres = [];
        setValue(genresRow, t("f_any"));
      }
      set("type")(v);
    }),
    genresRow,
    countriesRow,
    choiceRow(t("f_years"), t("f_years"), YEARS, () => f.years, set("years")),
    choiceRow(t("f_kp"), t("f_kp"), RATINGS, () => f.kp, set("kp")),
    choiceRow(t("f_imdb"), t("f_imdb"), RATINGS, () => f.imdb, set("imdb")),
    choiceRow(t("f_status"), t("f_status"), STATUSES, () => f.status, set("status")),
    toggleRow(t("f_uhd"), "", f.uhd, (_r, on) => set("uhd")(on)),
    choiceRow(t("f_sort"), t("f_sort"), SORTS, () => f.sort, set("sort")),
  ];

  const show = pill(t("f_show"), () => showResults(f), "search", "accent");
  show.setAttribute("data-autofocus", "");
  const reset = pill(t("f_reset"), () => {
    save("filter", null);
    // Rebuild this screen with the defaults.
    replace(filterScreen(merge(DEFAULTS, {})));
  });
  const list = h(
    "div.track.page-track.settings-track",
    { "data-scroll": "v", "data-line": "240" },
    h("h1.section-title", { text: t("nav_filter"), "data-scroll-top": "" }),
    h("div.filter-actions", { "data-group": "" }, show, reset),
    h("div.set-group", null, rows),
  );
  return { el: h("div.screen.settings", null, h("div.page-viewport", null, list)) };
}

function showResults(f: FilterState): void {
  const params = filterParams(f);
  log("filter: " + JSON.stringify(params));
  push(
    gridScreen<any>({
      title: t("filter_results"),
      tabs: [{ title: "", load: (page) => listItems(params, page) }],
      columns: 6,
      card: (it) => posterCard(it, () => openItem(it.id), "grid-card"),
      emptyText: t("section_empty"),
    }),
  );
}
