// Search: a text field (the webOS on-screen keyboard opens when it gets
// focus), recent queries, and results in the poster grid. Uses the official
// /v1/items/search (the site's header field searches "Название или имя").

import { clear, h } from "../dom";
import { log } from "../log";
import { load, save } from "../storage";
import { api } from "../api/client";
import { visibleItems } from "../api/items";
import { chip, posterCard } from "../ui/components";
import { icon } from "../ui/icons";
import { loadImages } from "../ui/lazy";
import { focus, resetTrack } from "../nav/focus";
import { push, type Screen } from "../ui/router";
import { openItem } from "./item";
import { t } from "../i18n";

const HISTORY_KEY = "search_history";
const HISTORY_MAX = 10;
const MIN_CHARS = 2;
const DEBOUNCE_MS = 700;

function recentQueries(): string[] {
  try {
    const v = JSON.parse(load(HISTORY_KEY) || "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch (e) {
    return [];
  }
}

function remember(q: string): void {
  const list = [q].concat(recentQueries().filter((x) => x.toLowerCase() !== q.toLowerCase())).slice(0, HISTORY_MAX);
  save(HISTORY_KEY, JSON.stringify(list));
}

export function openSearch(): void {
  push(searchScreen());
}

function searchScreen(): Screen {
  const input = h("input.focusable.search-input", {
    type: "text",
    placeholder: t("search_placeholder"),
    autocomplete: "off",
    spellcheck: "false",
  }) as HTMLInputElement;
  const field = h("div.search-field", null, icon("search", "icon search-icon"), input);
  const recent = h("div.search-recent", { "data-group": "" });
  const status = h("div.status.search-status");
  const grid = h("div.grid");
  const header = h("header.search-header", { "data-scroll-anchor": "", "data-scroll-top": "" }, field, recent, status);
  const track = h("div.track.page-track", { "data-scroll": "v", "data-line": "160" }, header, grid);
  const el = h("div.screen.search", null, h("div.page-viewport", null, track));

  let timer = 0;
  let generation = 0;
  let lastQuery = "";

  const renderRecent = () => {
    clear(recent);
    const list = recentQueries();
    if (!list.length || input.value.trim()) return;
    recent.appendChild(h("span.search-recent-label", null, icon("history"), h("span", { text: t("search_recent") })));
    list.forEach((q) =>
      recent.appendChild(
        chip(q, () => {
          input.value = q;
          run(true);
        }),
      ),
    );
  };

  const run = (focusResults: boolean) => {
    clearTimeout(timer);
    const q = input.value.trim();
    if (q === lastQuery && !focusResults) return;
    lastQuery = q;
    const gen = ++generation;
    if (q.length < MIN_CHARS) {
      clear(grid);
      status.textContent = "";
      renderRecent();
      return;
    }
    clear(recent);
    status.textContent = t("searching");
    api
      .get("items/search", { q, perpage: 48 })
      .then((r) => {
        if (gen !== generation) return;
        const items: any[] = visibleItems(r.items || []);
        clear(grid);
        resetTrack(track);
        status.textContent = items.length ? t("search_found", { n: items.length }) : t("search_nothing", { q });
        items.forEach((it) => grid.appendChild(posterCard(it, () => openItem(it.id), "grid-card")));
        loadImages(grid);
        if (items.length) remember(q);
        // Enter / a recent query: go to the results (this also hides the keyboard).
        if (focusResults && grid.firstElementChild) focus(grid.firstElementChild as HTMLElement);
      })
      .catch((e) => {
        if (gen !== generation) return;
        log("search: " + e, "err");
        status.textContent = t("search_error", { e: String(e) });
      });
  };

  input.addEventListener("input", () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => run(false), DEBOUNCE_MS);
    if (!input.value.trim()) renderRecent();
  });
  input.addEventListener("keydown", (e) => {
    if (e.keyCode === 13) {
      e.preventDefault();
      run(true);
    }
  });

  renderRecent();
  input.setAttribute("data-autofocus", "");

  return {
    el,
    menu: false,
    onKey: (a) => {
      // DOWN from the field: the first recent query, else the first result.
      if (a === "down" && document.activeElement === input) {
        const first = (recent.querySelector(".focusable") || grid.querySelector(".focusable")) as HTMLElement | null;
        if (first) focus(first);
        return true;
      }
      return false;
    },
    dispose: () => clearTimeout(timer),
  };
}
