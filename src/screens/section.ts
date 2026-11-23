// Catalogue section: tab chips + paged poster grid (Android RootActivity).

import { clear, h } from "../dom";
import { log } from "../log";
import { chip, posterCard, skeletonCards } from "../ui/components";
import { focus, focusFirstIn, resetTrack } from "../nav/focus";
import { refocus, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { openItem } from "./item";
import { loadImages } from "../ui/lazy";
import { t } from "../i18n";
import { SECTIONS, type Section, type TabId } from "./sections";

const COLUMNS = 6;

/** `tab`: the tab to open on (default: the first). */
export function sectionScreen(id: string, tab?: TabId): Screen {
  const section = SECTIONS.filter((s) => s.id === id)[0] as Section;
  let tabIdx = Math.max(0, tab ? section.tabs.map((x) => x.id).indexOf(tab) : 0);
  let page = 0;
  let pages = 1;
  let loading = false;
  let generation = 0;

  const tabs = h("div.tabs", { "data-group": "" });
  const grid = h("div.grid");
  const empty = h("div.status", { text: "" });
  const header = h("header.section-header", { "data-scroll-anchor": "", "data-scroll-top": "" }, h("h1.section-title", { text: section.title }), tabs);
  const track = h("div.track.page-track", { "data-scroll": "v", "data-line": "160" }, header, grid, empty);
  const el = h("div.screen.section", null, h("div.page-viewport", null, track));

  let touched = false;
  el.addEventListener("keydown", () => (touched = true));

  const renderTabs = () => {
    clear(tabs);
    section.tabs.forEach((t, i) =>
      tabs.appendChild(
        chip(t.title, () => {
          if (i === tabIdx) return;
          tabIdx = i;
          renderTabs();
          focus(tabs.children[i] as HTMLElement);
          restart();
        }, i === tabIdx),
      ),
    );
  };

  const loadMore = () => {
    if (loading || page >= pages) return;
    loading = true;
    const gen = generation;
    const next = page + 1;
    const skeletons = page === 0 ? skeletonCards(COLUMNS * 2) : [];
    skeletons.forEach((s) => grid.appendChild(s));
    section.tabs[tabIdx]
      .load(next)
      .then((r) => {
        if (gen !== generation) return;
        skeletons.forEach((s) => grid.removeChild(s));
        page = next;
        pages = r.pages || (r.items.length ? next + 1 : next);
        if (!r.items.length) pages = page;
        r.items.forEach((it) => {
          const card = posterCard(it, () => openItem(it.id), "grid-card");
          card.addEventListener("focus", () => onCardFocus(card));
          grid.appendChild(card);
          loadImages(card); // a page is 20 posters: fine to load now
        });
        empty.textContent = grid.children.length ? "" : t("section_empty");
        // First page: start on the first poster (Android RootActivity), unless
        // the user has started moving around the tabs.
        const first = grid.querySelector(".focusable") as HTMLElement | null;
        if (next === 1 && first && (!touched || !el.contains(document.activeElement))) focus(first);
        else if (next === 1) refocus();
      })
      .catch((e) => {
        if (gen !== generation) return;
        skeletons.forEach((s) => grid.removeChild(s));
        log(section.title + " page " + next + ": " + e, "err");
        toast(t("list_failed"), "error");
      })
      .then(() => {
        if (gen === generation) loading = false;
      });
  };

  // Load the next page when focus reaches the last two grid rows.
  const onCardFocus = (card: HTMLElement) => {
    const idx = Array.prototype.indexOf.call(grid.children, card);
    if (idx >= grid.children.length - COLUMNS * 2) loadMore();
  };

  const restart = () => {
    generation++;
    loading = false;
    page = 0;
    pages = 1;
    clear(grid);
    resetTrack(track);
    loadMore();
  };

  renderTabs();
  restart();

  return {
    el,
    onKey: (a) => {
      // Back from deep in the grid: jump to the top first (Android RootActivity).
      if (a === "back" && grid.contains(document.activeElement) && Array.prototype.indexOf.call(grid.children, document.activeElement) >= COLUMNS) {
        focusFirstIn(grid);
        return true;
      }
      return false;
    },
  };
}
