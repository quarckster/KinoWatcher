// Item details, TV layout (Android InfoActivity / activity_title_details_tv):
// full-bleed backdrop with scrims, info panel, action row, "Похожие" row.

import { clear, fmtDuration, fmtTime, h, plural } from "../dom";
import { log } from "../log";
import {
  backdropUrl, bestQualityLabel, buildPlaylist, episodeLabel, getItem, isSerial, posterUrl, resumeTime,
  similarItems, splitTitle, startIndex, toggleWatchlist, vote, type Episode,
} from "../api/items";
import { toggleWatchedAll } from "../api/watching";
import { fillRow, iconButton, pill, posterCard, row, skeletonCards } from "../ui/components";
import { push, refocus, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { icon } from "../ui/icons";
import { openEpisodes } from "./episodes";
import { startPlayer, startTrailer } from "./player";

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
    toast("Не удалось загрузить", "error");
  }
}

function watchLabel(item: any, playlist: Episode[]): string {
  if (!playlist.length) return "Нет видео";
  const ep = playlist[startIndex(playlist)];
  const t = resumeTime(ep);
  const many = playlist.length > 1;
  let s = t ? "Продолжить" : "Смотреть";
  if (many) s += " · " + episodeLabel(ep);
  if (t) s += " · с " + fmtTime(t);
  return isSerial(item) || many || t ? s : "Смотреть";
}

function ratings(item: any): HTMLElement {
  const parts: HTMLElement[] = [];
  const add = (label: string, value: any, cls: string) => {
    const v = Number(value);
    if (v > 0) parts.push(h("span.rating." + cls, null, icon("star"), h("b", { text: v.toFixed(1) }), h("span", { text: label })));
  };
  add("IMDb", item.imdb_rating, "imdb");
  add("КП", item.kinopoisk_rating, "kp");
  if (Number(item.rating_percentage) > 0) parts.push(h("span.rating.site", null, icon("like"), h("b", { text: item.rating_percentage + "%" })));
  return h("div.ratings", null, parts);
}

function meta(item: any): string {
  const out: string[] = [];
  if (item.year) out.push(String(item.year));
  if (item.countries && item.countries.length) out.push(item.countries.map((c: any) => c.title).join(", "));
  if (item.seasons && item.seasons.length) out.push(item.seasons.length + " " + plural(item.seasons.length, "сезон", "сезона", "сезонов"));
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

export function itemScreen(id: number): Screen {
  const backdrop = h("img.backdrop", { alt: "" });
  const hero = h("div.hero", { "data-scroll-anchor": "", "data-scroll-top": "" }, h("div.status", { text: "Загрузка…" }));
  const more = h("div.more");
  const track = h("div.track.page-track", { "data-scroll": "v", "data-line": "120" }, hero, more);
  const el = h("div.screen.item", null, backdrop, h("div.scrim-start"), h("div.scrim-bottom"), h("div.page-viewport", null, track));

  let item: any = null;
  let playlist: Episode[] = [];
  let watchBtn: HTMLElement | null = null;

  const render = () => {
    const [title, original] = splitTitle(item.title);
    const serial = isSerial(item);
    const hint = h("div.action-hint", { text: "" });
    watchBtn = pill(watchLabel(item, playlist), () => {
      if (!playlist.length) return;
      startPlayer(item, playlist, startIndex(playlist));
    }, "play", "accent");
    watchBtn.setAttribute("data-autofocus", "");

    const actions: HTMLElement[] = [watchBtn];
    if (serial) actions.push(pill("Сезоны и серии", () => openEpisodes(item, playlist), "list"));
    else if (playlist.length > 1) actions.push(pill("Части", () => openEpisodes(item, playlist), "list"));
    if (item.trailer && item.trailer.url) actions.push(pill("Трейлер", () => startTrailer(item, item.trailer.url), "movie"));
    actions.push(
      iconButton("like", "Нравится", () => doVote(true)),
      iconButton("dislike", "Не нравится", () => doVote(false)),
    );
    if (!serial) {
      const watched = playlist.length > 0 && playlist.every((e) => e.watching.status === 1);
      const eye = iconButton("eye", watched ? "Снять отметку «Просмотрено»" : "Отметить просмотренным", () => doToggleWatched(eye), watched ? "on" : "");
      actions.push(eye);
    } else {
      const wl = iconButton(item.in_watchlist ? "check" : "add", item.in_watchlist ? "Убрать из «Я смотрю»" : "Добавить в «Я смотрю»", () => doToggleWatchlist(wl), item.in_watchlist ? "on" : "");
      actions.push(wl);
    }
    actions.forEach((b) => b.addEventListener("focus", () => (hint.textContent = b.getAttribute("data-hint") || "")));

    const warnings: string[] = [];
    if (item.advert) warnings.push("В видео есть реклама");
    if (item.poor_quality) warnings.push("Низкое качество видео");

    const plot = h("button.focusable.plot", { text: item.plot || "" });
    plot.addEventListener("click", () => plot.classList.toggle("expanded"));

    clear(hero);
    hero.appendChild(
      h(
        "div.item-info",
        null,
        serial ? h("span.status-pill", { text: item.finished ? "Завершён" : "Выходит" }) : null,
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
    hero.appendChild(h("div.actions-wrap", null, h("div.actions", { "data-group": "" }, actions), hint));

    clear(more);
    const similar = row("Похожие");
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

  const doVote = (like: boolean) => {
    vote(item.id, like)
      .then((r) => toast(r.voted === false ? "Вы уже голосовали" : "Спасибо за голос! Нравится: " + (r.positive || 0) + ", не нравится: " + (r.negative || 0)))
      .catch((e) => toast("Не удалось проголосовать: " + e, "error"));
  };

  const doToggleWatched = (b: HTMLElement) => {
    toggleWatchedAll(item.id)
      .then((r) => {
        const watched = Number(r.watched) === 1;
        playlist.forEach((e) => (e.watching = { status: watched ? 1 : -1, time: 0 }));
        b.classList.toggle("on", watched);
        b.setAttribute("data-hint", watched ? "Снять отметку «Просмотрено»" : "Отметить просмотренным");
        if (watchBtn) watchBtn.querySelector("span span")!.textContent = watchLabel(item, playlist);
        toast(watched ? "Отмечено как просмотренное" : "Отметка снята");
      })
      .catch((e) => toast("Ошибка: " + e, "error"));
  };

  const doToggleWatchlist = (b: HTMLElement) => {
    toggleWatchlist(item.id)
      .then((on) => {
        item.in_watchlist = on;
        clear(b);
        b.appendChild(icon(on ? "check" : "add"));
        b.classList.toggle("on", on);
        b.setAttribute("data-hint", on ? "Убрать из «Я смотрю»" : "Добавить в «Я смотрю»");
        toast(on ? "Добавлено в «Я смотрю»" : "Убрано из «Я смотрю»");
      })
      .catch((e) => toast("Ошибка: " + e, "error"));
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
      hero.appendChild(h("div.status", { text: "Не удалось загрузить: " + e }));
    });

  return {
    el,
    onShow: (returning) => {
      // Back from the player / episodes: progress changed locally.
      if (returning && item && watchBtn) {
        const label = watchBtn.querySelector("span span");
        if (label) label.textContent = watchLabel(item, playlist);
      }
    },
  };
}
