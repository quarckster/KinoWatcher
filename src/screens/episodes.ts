// Seasons and episodes, TV layout (Android EpisodeActivity / activity_episode_tv):
// season chips + episode list on the left, preview and tracks on the right.
// Yellow key toggles "watched" on the focused episode (the Android app uses
// a long-press / MENU context menu; the LG remote has no MENU key).

import { clear, fmtDuration, h } from "../dom";
import { langAbbr, t, tn } from "../i18n";
import { log } from "../log";
import { resumeTime, seasonsOf, splitTitle, startIndex, type Episode } from "../api/items";
import { setWatched } from "../api/watching";
import { chip } from "../ui/components";
import { icon } from "../ui/icons";
import { push, type Screen } from "../ui/router";
import { toast } from "../ui/toast";
import { focus, resetTrack } from "../nav/focus";
import { startPlayer } from "./player";

function epName(ep: Episode): string {
  return ep.season !== undefined ? t("episode_n", { n: ep.video }) : t("part_n", { n: ep.video });
}

export function audioLabel(a: any): string {
  const who = (a.author && a.author.title) || (a.type && a.type.title) || "";
  const lang = a.lang ? langAbbr(a.lang) : "";
  return [who, lang ? "(" + lang + ")" : "", a.codec === "ac3" ? "AC3" : ""].filter(Boolean).join(" ");
}

export function openEpisodes(item: any, playlist: Episode[]): void {
  push(episodesScreen(item, playlist));
}

function episodesScreen(item: any, playlist: Episode[]): Screen {
  const [title, original] = splitTitle(item.title);
  const seasons = seasonsOf(playlist);
  let season = playlist.length ? playlist[startIndex(playlist)].season : undefined;

  const chips = h("div.track.chips-track", { "data-scroll": "h", "data-group": "", "data-pad": "120" });
  const list = h("div.track.ep-track", { "data-scroll": "v", "data-line": "200" });
  const listHeader = h("div.ep-list-header");
  const preview = h("img.ep-preview", { alt: "" });
  const pTitle = h("div.ep-preview-title");
  const pMeta = h("div.ep-preview-meta");
  const pTracks = h("div.ep-tracks");

  const el = h(
    "div.screen.episodes",
    null,
    h("div.ep-header", null, h("h1", { text: title }), original ? h("div.original", { text: original }) : null),
    h(
      "div.ep-cols",
      null,
      h(
        "div.ep-left",
        null,
        seasons.length > 1 ? h("div.chips-viewport", null, chips) : null,
        listHeader,
        h("div.ep-viewport", null, list),
      ),
      h("div.ep-right", null, h("div.ep-preview-frame", null, preview), pTitle, pMeta, pTracks),
    ),
    h("div.footer-hint", null, h("span", { text: t("hint_ok_watch") }), h("span.key-yellow", { text: "" }), h("span", { text: t("hint_yellow_mark") })),
  );

  const showPreview = (ep: Episode) => {
    if (ep.thumbnail) preview.setAttribute("src", ep.thumbnail);
    else preview.removeAttribute("src");
    pTitle.textContent = epName(ep) + (ep.episodeTitle ? ". " + ep.episodeTitle : "");
    const at = resumeTime(ep);
    pMeta.textContent = [fmtDuration(ep.duration), ep.watching.status === 1 ? t("watched") : at ? t("stopped_at", { n: Math.floor(at / 60) }) : ""].filter(Boolean).join(" · ");
    clear(pTracks);
    const audios = ep.audios.map(audioLabel).filter(Boolean);
    if (audios.length) pTracks.appendChild(h("div", null, h("h3", { text: t("audio") }), h("p", { text: audios.join(", ") })));
    const subs = ep.subtitles.map((s) => s.lang || "").filter(Boolean);
    if (subs.length) pTracks.appendChild(h("div", null, h("h3", { text: t("subtitles") }), h("p", { text: subs.join(", ") })));
  };

  const rowFor = (ep: Episode, idx: number): HTMLElement => {
    const at = resumeTime(ep);
    const state =
      ep.watching.status === 1
        ? icon("check", "icon ep-state watched")
        : at && ep.duration
          ? h("span.ep-progress", null, h("span.bar", { style: { width: Math.round((100 * at) / ep.duration) + "%" } }))
          : null;
    const r = h(
      "button.focusable.ep-row",
      { onclick: () => startPlayer(item, playlist, idx) },
      h("span.ep-num", { text: String(ep.video) }),
      h("span.ep-title", { text: ep.episodeTitle || epName(ep) }),
      h("span.ep-dur", { text: fmtDuration(ep.duration) }),
      state,
    );
    (r as any)._ep = ep;
    r.addEventListener("focus", () => showPreview(ep));
    return r;
  };

  const renderList = (focusIdx?: number): HTMLElement | null => {
    clear(list);
    resetTrack(list);
    const rows: HTMLElement[] = [];
    let target = -1;
    playlist.forEach((ep, idx) => {
      if (ep.season !== season) return;
      if (idx === focusIdx) target = rows.length;
      rows.push(rowFor(ep, idx));
    });
    rows.forEach((r) => list.appendChild(r));
    listHeader.textContent =
      season !== undefined
        ? t("season_n", { n: season }) + " · " + tn("episodes_n", rows.length)
        : tn("parts_n", rows.length);
    return rows[target >= 0 ? target : 0] || null;
  };

  const renderChips = () => {
    clear(chips);
    seasons.forEach((s) =>
      chips.appendChild(
        chip(t("season_n", { n: s }), () => {
          season = s;
          renderChips();
          const r = renderList();
          if (r) focus(r);
        }, s === season),
      ),
    );
  };

  const toggleWatched = (rowEl: HTMLElement) => {
    const ep: Episode = (rowEl as any)._ep;
    const watched = ep.watching.status !== 1;
    setWatched(ep, watched)
      .then(() => {
        ep.watching = { status: watched ? 1 : -1, time: 0 };
        const idx = playlist.indexOf(ep);
        const fresh = rowFor(ep, idx);
        list.replaceChild(fresh, rowEl);
        focus(fresh);
        toast(watched ? t("marked_watched") : t("mark_removed"));
      })
      .catch((e) => {
        log("toggle: " + e, "err");
        toast(t("error_x", { e: String(e) }), "error");
      });
  };

  renderChips();
  const initial = renderList(startIndex(playlist));
  if (initial) initial.setAttribute("data-autofocus", "");

  const screen: Screen = {
    el,
    menu: false,
    onKey: (a) => {
      const active = document.activeElement as HTMLElement;
      if (a === "yellow" && active && active.classList.contains("ep-row")) {
        toggleWatched(active);
        return true;
      }
      // Wrap around at the ends of the list (Android non-compact mode).
      if ((a === "up" || a === "down") && active && active.classList.contains("ep-row")) {
        const rows = list.children;
        if (a === "down" && active === rows[rows.length - 1] && rows.length > 1) return focus(rows[0] as HTMLElement), true;
        if (a === "up" && active === rows[0] && !seasons.length) return focus(rows[rows.length - 1] as HTMLElement), true;
      }
      return false;
    },
    onShow: (returning) => {
      if (!returning) return;
      // Back from the player: statuses changed locally; redraw, keep focus on the same episode.
      const last = screen.lastFocus;
      const ep: Episode | undefined = last ? (last as any)._ep : undefined;
      if (!ep) return;
      const r = renderList(playlist.indexOf(ep));
      if (r) focus(r);
    },
  };
  return screen;
}
