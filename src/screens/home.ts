// Home: rows of cards (the user's choice over the Android app's single grid).
// Row 1 "Продолжить просмотр" plays straight away; other cards open the item.

import { btn, h } from "../dom";
import { log } from "../log";
import { episodeLabel, history, listShortcut, splitTitle, watchingSerials, type ListResult } from "../api/items";
import { fillRow, posterCard, row, skeletonCards, wideCard } from "../ui/components";
import { icon } from "../ui/icons";
import { refocus, type Screen } from "../ui/router";
import { focus } from "../nav/focus";
import { openMenu, type MenuActions } from "./menu";
import { openItem, playFromHistory } from "./item";

interface RowDef {
  title: string;
  wide?: boolean;
  load: () => Promise<HTMLElement[]>;
}

function posters(items: any[]): HTMLElement[] {
  return items.map((it) => posterCard(it, () => openItem(it.id)));
}

function fromList(p: Promise<ListResult>): Promise<HTMLElement[]> {
  return p.then((r) => posters(r.items));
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
    const sub = (ep.season ? episodeLabel(ep) + " · " : "") + "осталось " + Math.max(1, Math.round((duration - time) / 60)) + " мин";
    const image = media.thumbnail || (item.posters && (item.posters.wide || item.posters.big)) || "";
    cards.push(wideCard(image, splitTitle(item.title)[0], sub, time / duration, () => playFromHistory(item.id, ep.season, ep.video)));
  });
  return cards;
}

const ROWS: RowDef[] = [
  { title: "Продолжить просмотр", wide: true, load: continueCards },
  { title: "Я смотрю", load: () => watchingSerials(1).then((items) => posters(items.sort((a, b) => (Number(b.new) || 0) - (Number(a.new) || 0)))) },
  { title: "Новые фильмы", load: () => fromList(listShortcut("fresh", { type: "movie" })) },
  { title: "Новые сериалы", load: () => fromList(listShortcut("fresh", { type: "serial" })) },
  { title: "Популярные фильмы", load: () => fromList(listShortcut("popular", { type: "movie" })) },
  { title: "Популярные сериалы", load: () => fromList(listShortcut("popular", { type: "serial" })) },
  { title: "Горячие фильмы", load: () => fromList(listShortcut("hot", { type: "movie" })) },
  { title: "Горячие сериалы", load: () => fromList(listShortcut("hot", { type: "serial" })) },
];

export function homeScreen(menu: MenuActions): Screen {
  const rowEls = ROWS.map((def) => {
    const r = row(def.title);
    fillRow(r.track, skeletonCards(def.wide ? 4 : 7, def.wide));
    return { def, r };
  });
  const menuBtn = btn(h("span.pill-inner", null, icon("menu"), h("span", { text: "Меню" })), () => openMenu(menu), "pill ghost");
  const header = h(
    "header.topbar",
    { "data-scroll-anchor": "", "data-scroll-top": "" },
    h("div.logo", null, h("span.logo-kino", { text: "kino" }), h("span.logo-watch", { text: "watch" })),
    h("div.topbar-actions", null, menuBtn),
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
    onShow: (returning) => {
      if (!returning) load(rowEls.length);
      // Back from an item or the player: refresh the progress rows only.
      else if (Date.now() - loadedAt > 5000) load(2);
    },
  };
}
