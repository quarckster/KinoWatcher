// Home: rows of cards, with the same content as the kino.watch site's home page.
// Row 1 "Продолжить просмотр" plays straight away; other cards open the item.

import { btn, h } from "../dom";
import { log } from "../log";
import { episodeLabel, history, listItems, listShortcut, splitTitle } from "../api/items";
import { fillRow, posterCard, row, skeletonCards, wideCard } from "../ui/components";
import { icon } from "../ui/icons";
import { brand } from "../ui/brand";
import { push, refocus, type Screen } from "../ui/router";
import { focus } from "../nav/focus";
import { openMenu, type MenuActions } from "./menu";
import { openItem, playFromHistory } from "./item";
import { sectionScreen } from "./section";
import type { TabId } from "./sections";
import { t, type Key } from "../i18n";
import { hiddenSections } from "../settings";
import { openSearch } from "./search";
import { userBar } from "./account";

interface RowDef {
  title: Key;
  wide?: boolean;
  /** The catalogue section this row belongs to (hidden with it in Settings). */
  section?: string;
  load: () => Promise<HTMLElement[]>;
}

function posters(items: any[]): HTMLElement[] {
  return items.map((it) => posterCard(it, () => openItem(it.id)));
}


async function continueCards(): Promise<HTMLElement[]> {
  const entries = await history(30);
  const seen: { [id: number]: boolean } = {};
  const cards: HTMLElement[] = [];
  entries.forEach((e: any) => {
    const item = e.item;
    const media = e.media || {};
    const duration = Number(media.duration) || 0;
    const time = Number(e.time) || 0;
    // Cap the row: wide thumbnails are the most expensive images on Home.
    if (!item || seen[item.id] || cards.length >= 12 || !duration || time < 5 || time > duration - 15) return;
    seen[item.id] = true;
    const ep = { season: media.snumber ? Number(media.snumber) : undefined, video: Number(media.number) || 1 };
    const sub = (ep.season ? episodeLabel(ep) + " · " : "") + t("min_left", { n: Math.max(1, Math.round((duration - time) / 60)) });
    const image = media.thumbnail || (item.posters && (item.posters.wide || item.posters.big)) || "";
    cards.push(wideCard(image, splitTitle(item.title)[0], sub, time / duration, () => playFromHistory(item.id, ep.season, ep.video)));
  });
  return cards;
}

// The same rows as the kino.watch site's home page (12 posters each, sorts
// from the site's "all" links), after the personal "Продолжить просмотр".
// `section`/`tab` say where the row's "Смотреть все" tile leads.
const SITE_ROWS: { title: Key; type: string; sort: string; section: string; tab: TabId; shortcut?: "popular" }[] = [
  // site: /movie?order=views&period=month (views over the month = the API's "popular")
  { title: "row_popular_movies", type: "movie", sort: "", shortcut: "popular", section: "movie", tab: "popular" },
  { title: "row_new_movies", type: "movie", sort: "created-", section: "movie", tab: "new" },
  { title: "row_popular_serials", type: "serial", sort: "watchers-", section: "serial", tab: "popular" },
  { title: "row_new_serials", type: "serial", sort: "created-", section: "serial", tab: "new" },
  { title: "row_new_concerts", type: "concert", sort: "created-", section: "concert", tab: "new" },
  { title: "row_new_3d", type: "3D", sort: "created-", section: "3d", tab: "new" },
  { title: "row_new_documovies", type: "documovie", sort: "created-", section: "documovie", tab: "new" },
  { title: "row_new_docuserials", type: "docuserial", sort: "created-", section: "docuserial", tab: "new" },
  { title: "row_new_tvshows", type: "tvshow", sort: "created-", section: "tvshow", tab: "new" },
];

const SITE_ROW_SIZE = 12;

/** "Смотреть все" tile at the end of a row (the site's row titles are links). */
function moreTile(section: string, tab: TabId): HTMLElement {
  return h(
    "button.focusable.card.more-card",
    { onclick: () => push(sectionScreen(section, tab)) },
    h("div.frame", null, h("span.more-inner", null, icon("next"), h("span", { text: t("see_all") }))),
  );
}

const ROWS: RowDef[] = ([{ title: "row_continue", wide: true, load: continueCards }] as RowDef[]).concat(
  SITE_ROWS.map((r) => ({
    title: r.title,
    section: r.section,
    load: () =>
      (r.shortcut
        ? listShortcut(r.shortcut, { type: r.type, perpage: SITE_ROW_SIZE })
        : listItems({ type: r.type, sort: r.sort, perpage: SITE_ROW_SIZE })
      ).then((res) => (res.items.length ? posters(res.items.slice(0, SITE_ROW_SIZE)).concat([moreTile(r.section, r.tab)]) : [])),
  })),
);

export function homeScreen(menu: MenuActions): Screen {
  const hidden = hiddenSections();
  const rowEls = ROWS.filter((def) => !def.section || hidden.indexOf(def.section) === -1).map((def) => {
    const r = row(t(def.title));
    fillRow(r.track, skeletonCards(def.wide ? 4 : 7, def.wide));
    return { def, r };
  });
  // Like the site's header: brand | search field | days left + avatar, plus
  // the TV menu button.
  const menuBtn = btn(icon("menu"), () => openMenu(menu), "icon-btn topbar-menu");
  menuBtn.setAttribute("aria-label", t("menu"));
  const user = userBar(menu.logout);
  const searchBtn = btn(h("span.search-pill-inner", null, icon("search"), h("span", { text: t("search_placeholder") })), openSearch, "search-pill");
  const header = h(
    "header.topbar",
    { "data-scroll-anchor": "", "data-scroll-top": "" },
    brand(),
    searchBtn,
    h("div.topbar-actions", { "data-group": "" }, user.el, menuBtn),
  );
  const track = h("div.track.page-track", { "data-scroll": "v" }, header, rowEls.map((x) => x.r.el));
  const el = h("div.screen.home", null, h("div.page-viewport", null, track));

  // Until the user presses a key, put focus on the first card of the topmost
  // row that has loaded (rows arrive asynchronously, in any order).
  let touched = false;
  el.addEventListener("keydown", () => (touched = true));
  const isTopmostLoaded = (rowEl: HTMLElement) => {
    for (let i = 0; i < rowEls.length; i++) {
      const r = rowEls[i].r;
      if (r.el === rowEl) return true;
      if (r.el.style.display !== "none" && r.track.querySelector(".focusable")) return false;
    }
    return false;
  };

  let loadedAt = 0;
  const load = (count: number) => {
    loadedAt = Date.now();
    rowEls.slice(0, count).forEach((x, i) => {
      // Stagger requests a little so the first rows win the network.
      window.setTimeout(() => {
        x.def
          .load()
          .then((cards) => {
            const active = document.activeElement as HTMLElement;
            const focusIdx = x.r.track.contains(active) ? Array.prototype.indexOf.call(x.r.track.children, active) : -1;
            if (!cards.length) {
              x.r.el.style.display = "none";
              if (focusIdx >= 0) refocus();
              return;
            }
            x.r.el.style.display = "";
            fillRow(x.r.track, cards);
            if (focusIdx >= 0) focus(cards[Math.min(focusIdx, cards.length - 1)]);
            else if (!touched && isTopmostLoaded(x.r.el)) focus(cards[0]);
            else if (!el.contains(document.activeElement)) refocus();
          })
          .catch((e) => {
            log(x.def.title + ": " + e, "err");
            x.r.el.style.display = "none";
          });
      }, i * 150);
    });
  };

  return {
    el,
    dispose: user.dispose,
    onShow: (returning) => {
      if (!returning) load(rowEls.length);
      // Back from an item or the player: refresh the progress row only.
      else if (Date.now() - loadedAt > 5000) load(1);
    },
  };
}
