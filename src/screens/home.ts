// Home: rows of cards, with the same content as the kino.watch site's home page.
// Row 1 "Продолжить просмотр" plays straight away (yellow removes the entry
// from history); other cards open the item.

import { btn, h, remove } from "../dom";
import { log } from "../log";
import { episodeLabel, history, listItems, listShortcut, splitTitle } from "../api/items";
import { clearHistoryItem, clearHistoryMedia } from "../api/library";
import { fillRow, pickOption, posterCard, row, skeletonCards, wideCard } from "../ui/components";
import { icon } from "../ui/icons";
import { brand } from "../ui/brand";
import { push, refocus, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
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


/** What the yellow key needs to remove a "Продолжить просмотр" card. */
interface ContinueEntry {
  itemId: number;
  mediaId: number;
  title: string;
  series: boolean;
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
    const card = wideCard(image, splitTitle(item.title)[0], sub, time / duration, () => playFromHistory(item.id, ep.season, ep.video));
    const entry: ContinueEntry = { itemId: item.id, mediaId: Number(media.id) || 0, title: splitTitle(item.title)[0], series: !!ep.season };
    (card as any)._entry = entry;
    cards.push(card);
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

/** Ask what to remove from history (as on the History screen), then do it. */
function askRemove(e: ContinueEntry, done: () => void): void {
  const options = [{ label: t("history_remove_episode"), value: "media" }];
  if (e.series) options.push({ label: t("history_remove_title"), value: "item" });
  pickOption(e.title, options, -1, (what) => {
    (what === "media" ? clearHistoryMedia(e.mediaId) : clearHistoryItem(e.itemId))
      .then(() => {
        done();
        toast(t("history_removed"));
      })
      .catch((err) => {
        log("continue: remove: " + err, "err");
        toast(t("error_x", { e: String(err) }), "error");
      });
  });
}

/** "[yellow] — remove" next to a row title, shown while focus is in the row. */
function rowKeyHint(r: { el: HTMLElement }, text: string): void {
  const title = r.el.querySelector(".row-title");
  if (title) title.appendChild(h("span.row-hint", null, h("span.key-yellow", { text: "" }), h("span", { text: text })));
  r.el.addEventListener("focusin", () => r.el.classList.add("focus-in"));
  r.el.addEventListener("focusout", () => r.el.classList.remove("focus-in"));
}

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
    if (def.load === continueCards) rowKeyHint(r, t("hint_remove"));
    return { def, r };
  });
  const cont = rowEls.filter((x) => x.def.load === continueCards)[0];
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

  /** Focus the first card of the topmost row that has any. */
  const focusTopCard = () => {
    for (let i = 0; i < rowEls.length; i++) {
      const r = rowEls[i].r;
      const c = r.el.style.display !== "none" ? (r.track.querySelector(".focusable") as HTMLElement | null) : null;
      if (c) return focus(c);
    }
    refocus();
  };

  /** Take a removed entry's card out of the row and focus its neighbour. */
  const dropContinueCard = (card: HTMLElement) => {
    const track = cont.r.track;
    const idx = Array.prototype.indexOf.call(track.children, card);
    const hadFocus = document.activeElement === card;
    remove(card);
    const left = track.querySelectorAll(".focusable");
    if (!left.length) cont.r.el.style.display = "none";
    if (!hadFocus) return;
    if (left.length) focus(left[Math.min(idx, left.length - 1)] as HTMLElement);
    else focusTopCard();
  };

  return {
    el,
    dispose: user.dispose,
    onKey: (a) => {
      if (a !== "yellow" || !cont) return false;
      const card = document.activeElement as HTMLElement | null;
      const entry: ContinueEntry | undefined = card && cont.r.track.contains(card) ? (card as any)._entry : undefined;
      if (!card || !entry) return false;
      askRemove(entry, () => dropContinueCard(card));
      return true;
    },
    onShow: (returning) => {
      if (!returning) load(rowEls.length);
      // Back from an item or the player: refresh the progress row only.
      else if (Date.now() - loadedAt > 5000) load(1);
    },
  };
}
