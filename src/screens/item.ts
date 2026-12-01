// Item details, TV layout:
// full-bleed backdrop with scrims, info panel, action row, "Похожие" row.

import { clear, fmtDuration, fmtTime, h } from "../dom";
import { t, tn } from "../i18n";
import { toggleOn } from "../settings";
import { log } from "../log";
import {
  backdropUrl, bestQualityLabel, buildPlaylist, episodeLabel, getItem, isSerial, posterUrl, resumeTime,
  similarItems, splitTitle, startIndex, toggleWatchlist, vote, type Episode,
} from "../api/items";
import { toggleWatchedAll } from "../api/watching";
import { fillRow, iconButton, pill, posterCard, row, skeletonCards, textDialog } from "../ui/components";
import { push, refocus, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { icon } from "../ui/icons";
import { openEpisodes } from "./episodes";
import { startPlayer, startTrailer } from "./player";
import { pickBookmarkFolder } from "./library";
import { castRow } from "./cast";

export function openItem(id: number): void {
  push(itemScreen(id));
}

/** "Продолжить просмотр" card: play the given episode right away. */
export async function playFromHistory(itemId: number, season: number | undefined, video: number): Promise<void> {
  try {
    const item = await getItem(itemId);
    const playlist = buildPlaylist(item);
    let idx = -1;
    for (let i = 0; i < playlist.length; i++) if (playlist[i].video === video && playlist[i].season === season) idx = i;
    if (idx < 0) return openItem(itemId);
    startPlayer(item, playlist, idx);
  } catch (e) {
    log("items/" + itemId + ": " + e, "err");
    toast(t("load_failed"), "error");
  }
}

function watchLabel(item: any, playlist: Episode[]): string {
  if (!playlist.length) return t("no_video");
  const ep = playlist[startIndex(playlist)];
  const at = resumeTime(ep);
  const many = playlist.length > 1;
  let s = at ? t("continue") : t("watch");
  if (many) s += " · " + episodeLabel(ep);
  if (at) s += " · " + t("from_time", { t: fmtTime(at) });
  return isSerial(item) || many || at ? s : t("watch");
}

function ratings(item: any): HTMLElement {
  const parts: HTMLElement[] = [];
  const add = (label: string, value: any, cls: string) => {
    const v = Number(value);
    if (v > 0) parts.push(h("span.rating." + cls, null, icon("star"), h("b", { text: v.toFixed(1) }), h("span", { text: label })));
  };
  add("IMDb", item.imdb_rating, "imdb");
  add(t("rating_kp"), item.kinopoisk_rating, "kp");
  if (Number(item.rating_percentage) > 0) parts.push(h("span.rating.site", null, icon("like"), h("b", { text: item.rating_percentage + "%" })));
  return h("div.ratings", null, parts);
}

function meta(item: any): string {
  const out: string[] = [];
  if (item.year) out.push(String(item.year));
  if (item.countries && item.countries.length) out.push(item.countries.map((c: any) => c.title).join(", "));
  if (item.seasons && item.seasons.length) out.push(tn("seasons_n", item.seasons.length));
  else if (item.duration && item.duration.total) out.push(fmtDuration(item.duration.total));
  return out.join(" · ");
}

function badges(item: any): HTMLElement {
  const out: HTMLElement[] = [];
  const q = bestQualityLabel(item);
  if (q) out.push(h("span.badge", { text: q }));
  if (Number(item.ac3)) out.push(h("span.badge", { text: "AC3" }));
  if (item.subtitles && item.subtitles !== "0") out.push(h("span.badge", { text: "CC" }));
  if (item.age_rating) out.push(h("span.badge", { text: String(item.age_rating) }));
  return h("div.badges", null, out);
}

/** Most lines the description shows on the item page. */
const PLOT_LINES = 4;
const PLOT_LINE_PX = 42; // .plot line-height

/**
 * Clamp the description so the info panel ends above the buttons: a long
 * title, genres and warnings leave less room for it. Without this a long
 * plot ran over the buttons and took RIGHT from "Watch" (it overlapped them).
 */
function fitPlot(plot: HTMLElement, actions: HTMLElement): void {
  const info = plot.parentElement as HTMLElement;
  const text = plot.firstChild as HTMLElement;
  const limit = actions.offsetTop - 32;
  const clamp = (n: number) => {
    text.style.webkitLineClamp = String(n);
    text.style.maxHeight = n * PLOT_LINE_PX + "px";
  };
  let lines = PLOT_LINES;
  plot.style.display = "";
  clamp(lines);
  while (lines > 1 && info.offsetTop + info.offsetHeight > limit) clamp(--lines);
  // Even one line doesn't fit (very long title + warnings): drop it.
  plot.style.display = info.offsetTop + info.offsetHeight > limit ? "none" : "";
}

export function itemScreen(id: number): Screen {
  const backdrop = h("img.backdrop", { alt: "" });
  const hero = h("div.hero", { "data-scroll-anchor": "", "data-scroll-top": "" }, h("div.status", { text: t("loading") }));
  const more = h("div.more");
  const track = h("div.track.page-track", { "data-scroll": "v", "data-line": "120" }, hero, more);
  const el = h("div.screen.item", null, backdrop, h("div.scrim-start"), h("div.scrim-bottom"), h("div.page-viewport", null, track));

  let item: any = null;
  let playlist: Episode[] = [];
  let watchBtn: HTMLElement | null = null;
  let restartBtn: HTMLElement | null = null;
  let fit = () => {};

  /** "From the beginning" only when "Continue" would resume mid-episode. */
  const showRestart = () => {
    if (!restartBtn) return;
    const resumes = playlist.length > 0 && resumeTime(playlist[startIndex(playlist)]) > 0;
    restartBtn.style.display = resumes ? "" : "none";
  };

  const render = () => {
    const [title, original] = splitTitle(item.title);
    const serial = isSerial(item);
    const hint = h("div.action-hint", { text: "" });
    watchBtn = pill(watchLabel(item, playlist), () => {
      if (!playlist.length) return;
      startPlayer(item, playlist, startIndex(playlist));
    }, "play", "accent");
    watchBtn.setAttribute("data-autofocus", "");
    // "Continue" resumes; this one plays the same episode from 0:00.
    restartBtn = iconButton("replay", t("from_start"), () => {
      if (playlist.length) startPlayer(item, playlist, startIndex(playlist), true);
    });
    showRestart();

    const actions: HTMLElement[] = [watchBtn, restartBtn];
    if (serial) actions.push(pill(t("seasons_episodes"), () => openEpisodes(item, playlist), "list"));
    // Random episode, then the rest of the series shuffled.
    if (serial && playlist.length > 1 && toggleOn("random_episode_button")) actions.push(iconButton("shuffle", t("random_episode"), playRandom));
    else if (playlist.length > 1) actions.push(pill(t("parts"), () => openEpisodes(item, playlist), "list"));
    if (item.trailer && item.trailer.url) actions.push(pill(t("trailer"), () => startTrailer(item, item.trailer.url), "movie"));
    actions.push(
      iconButton("like", t("like"), () => doVote(true)),
      iconButton("dislike", t("dislike"), () => doVote(false)),
      iconButton("bookmark", t("nav_bookmarks"), () => pickBookmarkFolder(item)),
    );
    if (!serial) {
      const watched = playlist.length > 0 && playlist.every((e) => e.watching.status === 1);
      const eye = iconButton("eye", watched ? t("unmark_watched") : t("mark_watched"), () => doToggleWatched(eye), watched ? "on" : "");
      actions.push(eye);
    } else {
      const wl = iconButton(item.in_watchlist ? "check" : "add", item.in_watchlist ? t("watchlist_remove") : t("watchlist_add"), () => doToggleWatchlist(wl), item.in_watchlist ? "on" : "");
      actions.push(wl);
    }
    actions.forEach((b) => b.addEventListener("focus", () => (hint.textContent = b.getAttribute("data-hint") || "")));

    const warnings: string[] = [];
    if (item.advert) warnings.push(t("has_ads"));
    if (item.poor_quality) warnings.push(t("poor_quality"));

    // OK on the description opens it in full; on the page it gets as many
    // lines as fit above the buttons (fitPlot).
    const plot = h("button.focusable.plot", null, h("div.plot-text", { text: item.plot || "" }));
    plot.addEventListener("click", () => textDialog(title, item.plot || ""));

    clear(hero);
    hero.appendChild(
      h(
        "div.item-info",
        null,
        serial ? h("span.status-pill", { text: item.finished ? t("finished") : t("ongoing") }) : null,
        h("h1.title", { text: title }),
        original ? h("div.original", { text: original }) : null,
        ratings(item),
        h("div.meta", { text: meta(item) }),
        badges(item),
        item.genres && item.genres.length ? h("div.genres", { text: item.genres.map((g: any) => g.title).join(", ") }) : null,
        item.plot ? plot : null,
        warnings.length ? h("div.warning", { text: warnings.join(" · ") }) : null,
      ),
    );
    const actionsWrap = h("div.actions-wrap", null, h("div.actions", { "data-group": "" }, actions), hint);
    hero.appendChild(actionsWrap);
    fit = () => (item.plot ? fitPlot(plot, actionsWrap) : undefined);
    fit();

    clear(more);
    const cast = castRow(item);
    if (cast) {
      more.appendChild(cast.el);
      fillRow(cast.track, cast.cards);
    }
    const similar = row(t("similar"));
    fillRow(similar.track, skeletonCards(7));
    more.appendChild(similar.el);
    similarItems(item.id)
      .then((items) => {
        if (!items.length) return (similar.el.style.display = "none");
        fillRow(similar.track, items.map((it) => posterCard(it, () => openItem(it.id))));
      })
      .catch((e) => {
        log("similar: " + e, "warn");
        similar.el.style.display = "none";
      });

    refocus();
  };

  const playRandom = () => {
    const order = playlist.slice();
    for (let i = order.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      const x = order[i];
      order[i] = order[j];
      order[j] = x;
    }
    startPlayer(item, order, 0, true);
  };

  const doVote = (like: boolean) => {
    vote(item.id, like)
      .then((r) => toast(r.voted === false ? t("already_voted") : t("vote_thanks", { p: r.positive || 0, n: r.negative || 0 })))
      .catch((e) => toast(t("vote_failed", { e: String(e) }), "error"));
  };

  const doToggleWatched = (b: HTMLElement) => {
    toggleWatchedAll(item.id)
      .then((r) => {
        const watched = Number(r.watched) === 1;
        playlist.forEach((e) => (e.watching = { status: watched ? 1 : -1, time: 0 }));
        b.classList.toggle("on", watched);
        b.setAttribute("data-hint", watched ? t("unmark_watched") : t("mark_watched"));
        if (watchBtn) watchBtn.querySelector("span span")!.textContent = watchLabel(item, playlist);
        showRestart();
        toast(watched ? t("marked_watched") : t("mark_removed"));
      })
      .catch((e) => toast(t("error_x", { e: String(e) }), "error"));
  };

  const doToggleWatchlist = (b: HTMLElement) => {
    toggleWatchlist(item.id)
      .then((on) => {
        item.in_watchlist = on;
        clear(b);
        b.appendChild(icon(on ? "check" : "add"));
        b.classList.toggle("on", on);
        b.setAttribute("data-hint", on ? t("watchlist_remove") : t("watchlist_add"));
        toast(on ? t("watchlist_added") : t("watchlist_removed"));
      })
      .catch((e) => toast(t("error_x", { e: String(e) }), "error"));
  };

  getItem(id)
    .then((it) => {
      item = it;
      playlist = buildPlaylist(item);
      backdrop.setAttribute("src", posterUrl(item, "wide") || posterUrl(item, "big"));
      backdropUrl(item).then((url) => url && backdrop.setAttribute("src", url));
      log("Item " + id + " '" + item.title + "' type=" + item.type + ", " + playlist.length + " videos");
      render();
    })
    .catch((e) => {
      log("items/" + id + ": " + e, "err");
      clear(hero);
      hero.appendChild(h("div.status", { text: t("load_failed_x", { e: String(e) }) }));
    });

  return {
    el,
    onShow: (returning) => {
      // Measured while hidden (opened and left before it loaded): measure again.
      if (returning) fit();
      // Back from the player / episodes: progress changed locally.
      if (returning && item && watchBtn) {
        const label = watchBtn.querySelector("span span");
        if (label) label.textContent = watchLabel(item, playlist);
        showRestart();
      }
    },
  };
}
