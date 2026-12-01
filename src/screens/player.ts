// Player screen:
// - controls hidden: LEFT/RIGHT seek ±10 s, OK/UP/DOWN show the controls,
//   Back exits; OK activates the Skip/Next button when it's shown
// - controls visible: normal focus; on the seek bar LEFT/RIGHT seek in steps
//   that grow from 10 s to 60 s while held (legacy player), committed 600 ms
//   after the last key; Back hides the controls; they auto-hide after 3 s
// - colour keys: red = audio, green = subtitles, yellow = quality (LG remote)

import { MARKTIME_INTERVAL_MS, SEEK_COMMIT_MS, SEEK_STEP_S, type StreamType } from "../config";
import { btn, fmtTime, h, two } from "../dom";
import { log } from "../log";
import { isTokenExpired, refreshToken } from "../api/auth";
import { buildPlaylist, ensureLinks, episodeLabel, getItem, isSerial, resumeTime, splitTitle, streamUrl, type Episode } from "../api/items";
import { introSegments, type Segments } from "../api/intro";
import { WatchReporter } from "../api/watching";
import { nativeHlsSupported, Player, type Engine, type TrackInfo } from "../player/player";
import { serviceAvailable } from "../player/service";
import { controlsTimeoutMs, engineSetting, qualityHeight, qualitySetting, setSetting, streamTypeSetting, toggleOn } from "../settings";
import { findRemembered, forcedTrack, loadMemory, normalise, occurrence, saveMemory } from "../player/memory";
import { loadSubtitleAsVtt } from "../player/subtitles";
import { repeatCount, type Action } from "../nav/keys";
import { focus } from "../nav/focus";
import { pickOption, type Option } from "../ui/components";
import * as i18n from "../i18n";
import { icon } from "../ui/icons";
import { hasLayer, pop, push, type Screen } from "../ui/router";
import { toast } from "../ui/toast";

interface PlayerOpts {
  fromStart?: boolean;
  /** Play this URL as a trailer: no reporting, no playlist. */
  trailerUrl?: string;
  /** Subtitle line for such a stream (default "Trailer"; "Live" for TV). */
  label?: string;
}

/** `fromStart`: ignore resume points (random episode). */
export function startPlayer(item: any, playlist: Episode[], index: number, fromStart = false): void {
  push(playerScreen(item, playlist, index, { fromStart }));
}

export function startTrailer(item: any, url: string): void {
  const ep: Episode = {
    itemId: item.id, mediaId: 0, video: 1, episodeTitle: i18n.t("trailer"), thumbnail: "", duration: 0,
    watching: { status: -1, time: 0 }, files: [], subtitles: [], audios: [],
  };
  push(playerScreen(item, [ep], 0, { trailerUrl: url }));
}

/** A live TV channel: plays like a trailer (no progress reporting), labelled "Live". */
export function startLive(title: string, url: string): void {
  const ep: Episode = {
    itemId: 0, mediaId: 0, video: 1, episodeTitle: "", thumbnail: "", duration: 0,
    watching: { status: -1, time: 0 }, files: [], subtitles: [], audios: [],
  };
  push(playerScreen({ id: 0, title }, [ep], 0, { trailerUrl: url, label: i18n.t("live") }));
}

/** The engine without the native player service. */
function fallbackEngine(): Engine {
  const saved = engineSetting();
  if (saved && saved !== "service") return saved;
  return nativeHlsSupported() ? "native" : "hlsjs";
}

/** The chosen engine; unless another was chosen, the native player when it can run here. */
function defaultEngine(): Engine {
  return engineSetting() || "service";
}

function engineLabel(e: Engine): string {
  return e === "hlsjs" ? "hls.js" : e === "service" ? "KinoWatcher" : i18n.t("builtin");
}

/** "audio2:01. Дубляж (rus)" → "Дубляж (rus)". */
function prettyTrack(label: string): string {
  return String(label || "").replace(/^[^:]*:/, "").replace(/^\s*\d+\.\s*/, "").trim() || label;
}

/**
 * Channel layout ("5.1", "2.0") of an audio track. The stream doesn't say,
 * but its tracks are numbered ("03. Оригинал (ENG)") after the API's
 * `audios[].index`, which has `channels`.
 */
function channelsOf(label: string, audios: any[]): string {
  const m = /^(?:[^:.]*:)?\s*(\d+)\./.exec(String(label || ""));
  const a = m ? audios.filter((x) => x && x.index === Number(m[1]))[0] : null;
  const n = a ? Number(a.channels) : 0;
  if (!n) return "";
  return n === 1 ? "1.0" : n === 2 ? "2.0" : n === 6 ? "5.1" : n === 8 ? "7.1" : n + " ch";
}

/** A track button labelled with the remote's colour key that opens the same menu. */
function keyPill(colour: string, onClick: () => void): { pill: HTMLElement; text: HTMLElement } {
  const text = h("span.pill-text");
  return { pill: btn(h("span", null, h("span.key-" + colour), text), onClick, "track-pill"), text };
}

function playerScreen(item: any, playlist: Episode[], startIdx: number, opts: PlayerOpts): Screen {
  const [itemTitle] = splitTitle(item.title);
  const trailer = !!opts.trailerUrl;
  let engine = defaultEngine();
  const streamType = streamTypeSetting();
  const quality = qualitySetting();
  const autoNext = toggleOn("next_episode");
  const skipIntro = toggleOn("skip_intro");

  // ---- DOM ----
  const video = h("video.video", { autoplay: true }) as HTMLVideoElement;
  const spinner = h("div.spinner.hidden");
  const osd = h("div.osd.hidden");
  const skipBtn = btn("", () => onSkip(), "pill skip-btn hidden");
  const title = h("div.p-title", { text: itemTitle });
  const subtitle = h("div.p-subtitle");
  const clock = h("div.p-clock");
  // In the order of the remote's colour keys.
  const audio = keyPill("red", () => pickAudio());
  const subs = keyPill("green", () => pickSubs());
  const qual = keyPill("yellow", () => pickQuality());
  const audioPill = audio.pill;
  const subsPill = subs.pill;
  const qualityPill = qual.pill;
  const pos = h("span.p-time");
  const dur = h("span.p-time.dur");
  const played = h("div.played");
  const buffered = h("div.buffered");
  const thumb = h("div.seek-thumb");
  const seekbar = h("button.focusable.seekbar", null, h("div.rail", null, buffered, played, thumb));
  const restartBtn = btn(icon("replay"), () => restart(), "round");
  restartBtn.setAttribute("aria-label", i18n.t("from_start"));
  const prevBtn = btn(icon("prev"), () => playIndex(idx - 1, "prev"), "round");
  const rwBtn = btn(h("span.round-text", { text: "−10" }), () => seekBy(-SEEK_STEP_S), "round");
  const playBtn = btn(icon("pause"), () => player.togglePlay(), "round big");
  const ffBtn = btn(h("span.round-text", { text: "+10" }), () => seekBy(SEEK_STEP_S), "round");
  const nextBtn = btn(icon("next"), () => playIndex(idx + 1, "next"), "round");

  const controls = h(
    "div.controls.hidden",
    null,
    h(
      "div.p-top",
      null,
      h("div.p-titles", null, title, subtitle),
      clock,
      h("div.track-pills", { "data-group": "" }, audioPill, subsPill, qualityPill),
    ),
    h(
      "div.p-bottom",
      null,
      h("div.timeline", null, pos, seekbar, dur),
      h("div.p-buttons", { "data-group": "" }, restartBtn, prevBtn, rwBtn, playBtn, ffBtn, nextBtn),
    ),
  );
  const stats = h("div.p-stats.hidden");
  const el = h("div.screen.player", null, video, spinner, osd, controls, skipBtn, stats);
  const player = new Player(video);
  player.stereoAs51 = toggleOn("seamless_dubs");

  // ---- state ----
  let idx = startIdx;
  let ep = playlist[idx];
  let reporter: WatchReporter | null = null;
  let segs: Segments | null = null;
  let introSkipped = false;
  let ended = false;
  let stopped = false;
  let visible = false;
  let hideTimer = 0;
  let osdTimer = 0;
  let pendingSeek: number | null = null;
  let seekTimer = 0;
  let audioApplied = false;
  let capApplied = false;
  let subsApplied = false;
  let externalLoaded: { [i: number]: TextTrack } = {};
  let externalActive = -1;
  let skipKind: "" | "intro" | "outro" = "";
  let currentUrl = "";
  /** Where this episode was asked to start: a reload before playback gets going starts there again. */
  let startedAt = 0;

  // ---- controls visibility ----
  const armHide = () => {
    clearTimeout(hideTimer);
    const ms = controlsTimeoutMs(); // Settings: 2–20 s, or 0 = never
    if (!ms) return;
    hideTimer = window.setTimeout(() => {
      if (hasLayer() || player.media.paused) return armHide();
      hideControls();
    }, ms);
  };
  const showControls = (focusEl?: HTMLElement) => {
    if (!visible) {
      visible = true;
      controls.classList.remove("hidden");
      updateTimeline();
    }
    if (focusEl) focus(focusEl);
    else if (!controls.contains(document.activeElement)) focus(playBtn);
    armHide();
  };
  const hideControls = () => {
    visible = false;
    clearTimeout(hideTimer);
    controls.classList.add("hidden");
    if (controls.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  };

  const flash = (text: string) => {
    osd.textContent = text;
    osd.classList.remove("hidden");
    clearTimeout(osdTimer);
    osdTimer = window.setTimeout(() => osd.classList.add("hidden"), 1500);
  };

  // ---- timeline ----
  const duration = () => (isFinite(player.media.duration) && player.media.duration > 0 ? player.media.duration : ep.duration);
  const updateTimeline = () => {
    const d = duration();
    const t = pendingSeek !== null ? pendingSeek : player.media.currentTime;
    pos.textContent = fmtTime(t);
    dur.textContent = toggleOn("remaining_time") ? "−" + fmtTime(d - t) : fmtTime(d);
    const pct = d > 0 ? (100 * t) / d : 0;
    played.style.width = pct + "%";
    thumb.style.left = pct + "%";
    const b = player.media.buffered;
    if (b.length && d > 0) buffered.style.width = (100 * b.end(b.length - 1)) / d + "%";
    seekbar.classList.toggle("pending", pendingSeek !== null);
  };
  dur.addEventListener("click", () => setSetting("remaining_time", !toggleOn("remaining_time")));

  const seekBy = (delta: number) => {
    const d = duration();
    const base = pendingSeek !== null ? pendingSeek : player.media.currentTime;
    pendingSeek = Math.max(0, Math.min(d > 1 ? d - 1 : base + delta, base + delta));
    updateTimeline();
    if (!visible) flash((delta > 0 ? "» " : "« ") + fmtTime(pendingSeek) + " / " + fmtTime(d));
    clearTimeout(seekTimer);
    seekTimer = window.setTimeout(() => {
      if (pendingSeek === null) return;
      player.seekTo(pendingSeek);
      pendingSeek = null;
      updateTimeline();
    }, SEEK_COMMIT_MS);
  };
  /** Back to 0:00, as if the episode had just started (the intro may be skipped again). */
  const restart = () => {
    clearTimeout(seekTimer);
    pendingSeek = null;
    introSkipped = false;
    startedAt = 0;
    player.seekTo(0);
    updateTimeline();
  };
  /** Legacy player: min(6, repeat/4 + 1) × 10 s while the key is held. */
  const heldStep = (rep: number) => Math.min(6, Math.floor(rep / 4) + 1) * SEEK_STEP_S;

  // ---- tracks ----
  const audioTracks = () => player.audioTracks();
  const streamSubs = () => player.textTracks();

  const renderPills = () => {
    const levels = player.levels();
    qualityPill.style.display = levels.length > 1 ? "" : "none";
    if (levels.length > 1) {
      const cur = player.currentLevel();
      const playing = player.playingLevelHeight();
      qual.text.textContent = i18n.t("quality_x", { v: cur < 0 ? i18n.t("auto") + (playing ? " (" + playing + "p)" : "") : levels[cur].label });
    }
    const at = audioTracks();
    audioPill.style.display = at.length > 1 ? "" : "none";
    const a = at.filter((t) => t.active)[0];
    audio.text.textContent = i18n.t("audio_x", { v: a ? prettyTrack(a.label) : "—" });
    const st = streamSubs();
    const hasSubs = st.length > 0 || ep.subtitles.length > 0;
    subsPill.style.display = hasSubs ? "" : "none";
    const s = st.filter((t) => t.active)[0];
    subs.text.textContent = i18n.t("subtitles_x", { v: s ? prettyTrack(s.label) : externalActive >= 0 ? ep.subtitles[externalActive].lang || i18n.t("subs_on") : i18n.t("subs_off") });
    playBtn.innerHTML = "";
    playBtn.appendChild(icon(player.media.paused ? "play" : "pause"));
    prevBtn.style.display = idx > 0 && !trailer ? "" : "none";
    nextBtn.style.display = idx < playlist.length - 1 && !trailer ? "" : "none";
  };

  const applyMemory = () => {
    if (trailer) return;
    const mem = loadMemory(ep.itemId);
    const at = audioTracks();
    if (!audioApplied && at.length) {
      audioApplied = true;
      if (mem.audio) {
        const t = findRemembered(at, mem.audio, mem.audioOcc || 0);
        if (t && !t.active) player.setAudioTrack(t.id);
        else if (!t) toast(i18n.t("remembered_audio_missing", { v: mem.audio }));
      }
    }
    const st = streamSubs();
    if (!subsApplied && st.length) {
      subsApplied = true;
      if (mem.sub === "off") player.setTextTrack(-1);
      else if (mem.sub) {
        const t = findRemembered(st, mem.sub);
        if (t) player.setTextTrack(t.id);
        else toast(i18n.t("remembered_subs_missing", { v: mem.sub }));
      } else {
        const f = forcedTrack(st);
        if (f) player.setTextTrack(f.id);
      }
    }
  };

  player.onTracksChanged = () => {
    // "Качество по умолчанию" (Settings): cap hls.js's automatic quality.
    if (!capApplied && player.levels().length) {
      capApplied = true;
      const cap = qualityHeight(quality);
      if (cap) player.capHeight(cap);
    }
    applyMemory();
    renderPills();
  };
  // Recovery, per the kino.watch developers: stream links are signed and
  // expire after 24 h (a 403 means "fetch the item again", never "retry the
  // same URL"), and some titles / ISPs fail with hls4 but play with hls2.
  let recoveryStep = 0;
  let typeOverride: StreamType | null = null;
  const recover = async (msg: string) => {
    recoveryStep++;
    const t = player.media.currentTime > 1 ? player.media.currentTime : startedAt;
    if (recoveryStep === 1) {
      log("Playback failed (" + msg + "), fetching fresh links", "warn");
      try {
        const fresh = buildPlaylist(await getItem(item.id));
        const f = fresh.filter((e) => e.season === ep.season && e.video === ep.video)[0];
        if (f) {
          ep.files = f.files;
          ep.subtitles = f.subtitles;
        }
      } catch (e) {
        log("items/" + item.id + ": " + e, "err");
      }
    } else if ((typeOverride || streamType) === "hls4") {
      log("hls4 failed again, falling back to hls2", "warn");
      typeOverride = "hls2";
      toast(i18n.t("hls4_fallback"));
    } else {
      toast(msg, "error", 6000);
      showControls(playBtn);
      return;
    }
    if (!stopped) startEpisode(t);
  };
  // The native player failed (not expired links): carry on with hls.js.
  player.onEngineFailed = (msg) => {
    if (stopped) return;
    toast(i18n.t("native_failed", { e: msg }), "error", 5000);
    engine = "hlsjs";
    const t = player.media.currentTime;
    startEpisode(t > 1 ? t : startedAt);
  };
  player.onFatal = (msg) => {
    if (!trailer && !stopped && recoveryStep < 2) {
      recover(msg);
      return;
    }
    toast(msg, "error", 6000);
    showControls(playBtn);
  };

  const pickAudio = () => {
    const at = audioTracks();
    if (!at.length) return toast(i18n.t("no_tracks"));
    const options: Option<TrackInfo>[] = at.map((t) => ({
      label: prettyTrack(t.label),
      sub: channelsOf(t.label, ep.audios),
      value: t,
    }));
    const sel = at.map((t) => t.active).indexOf(true);
    pickOption(i18n.t("audio"), options, sel, (t) => {
      player.setAudioTrack(t.id);
      saveMemory(ep.itemId, { audio: normalise(t.label), audioOcc: occurrence(at, t.id) });
    });
  };

  const pickSubs = () => {
    const st = streamSubs();
    if (st.length) {
      const options: Option<number>[] = [{ label: i18n.t("off_option"), value: -1 }].concat(st.map((t) => ({ label: prettyTrack(t.label), sub: t.lang, value: t.id })));
      const sel = st.map((t) => t.active).indexOf(true) + 1;
      return pickOption(i18n.t("subtitles"), options, sel, (id) => {
        player.setTextTrack(id);
        const t = st.filter((x) => x.id === id)[0];
        saveMemory(ep.itemId, { sub: t ? normalise(t.label) : "off" });
      });
    }
    // No subtitles in the stream (hls2/hls): load the API's .srt files.
    const options: Option<number>[] = [{ label: i18n.t("off_option"), value: -1 }].concat(ep.subtitles.map((s, i) => ({ label: s.lang || i18n.t("subtitles_n", { n: i + 1 }), value: i })));
    pickOption(i18n.t("subtitles"), options, externalActive + 1, async (i) => {
      if (i < 0) {
        externalActive = -1;
        player.showExternal(null);
        saveMemory(ep.itemId, { sub: "off" });
        return renderPills();
      }
      try {
        const s = ep.subtitles[i];
        if (!externalLoaded[i]) externalLoaded[i] = player.addExternalSubtitle(await loadSubtitleAsVtt(s.url), s.lang || "sub", s.lang || "");
        player.showExternal(externalLoaded[i]);
        externalActive = i;
        saveMemory(ep.itemId, { sub: normalise(s.lang || "") });
        renderPills();
      } catch (e) {
        toast(i18n.t("subs_load_failed"), "error");
      }
    });
  };

  const pickQuality = () => {
    const levels = player.levels();
    if (levels.length < 2) return toast(i18n.t("native_quality"));
    const sorted = levels.slice().sort((a, b) => b.height - a.height);
    const options: Option<number>[] = [{ label: i18n.t("auto_option"), value: -1 }].concat(sorted.map((l) => ({ label: l.label, value: l.id })));
    const cur = player.currentLevel();
    const sel = cur < 0 ? 0 : sorted.map((l) => l.id).indexOf(cur) + 1;
    pickOption(i18n.t("quality"), options, sel, (id) => player.setLevel(id));
  };

  // ---- intro / outro ----
  const onSkip = () => {
    if (skipKind === "intro" && segs && segs.intro) {
      player.seekTo(segs.intro.end);
      hideSkip();
    } else if (skipKind === "outro") {
      if (reporter) reporter.finish();
      playIndex(idx + 1, "outro");
    }
  };
  const showSkip = (kind: "intro" | "outro") => {
    if (skipKind === kind || !toggleOn("skip_intro_button")) return;
    skipKind = kind;
    skipBtn.textContent = kind === "intro" ? i18n.t("skip_intro") : i18n.t("next_episode");
    skipBtn.classList.remove("hidden");
    if (!visible) focus(skipBtn, false);
  };
  const hideSkip = () => {
    if (!skipKind) return;
    skipKind = "";
    skipBtn.classList.add("hidden");
    if (document.activeElement === skipBtn) skipBtn.blur();
  };

  // ---- ticks ----
  const tick = () => {
    if (stopped) return;
    if (visible) updateTimeline();
    const t = player.media.currentTime;
    const d = duration();
    if (segs) {
      const intro = segs.intro;
      const outro = segs.outro;
      const inIntro = !!intro && t >= intro.start && t < intro.end - 1;
      const inOutro = !!outro && t >= outro.start && t < d - 1 && idx < playlist.length - 1;
      if (inIntro && skipIntro && !introSkipped && !player.media.paused) {
        introSkipped = true;
        player.seekTo((intro as any).end);
        toast(i18n.t("intro_skipped"));
      } else if (inIntro) showSkip("intro");
      else if (inOutro) showSkip("outro");
      else hideSkip();
    }
    // HLS streams don't always reach "ended" (end = duration - 1 s).
    if (!ended && !player.media.paused && d > 0 && isFinite(player.media.duration) && t >= player.media.duration - 1) onEnded();
  };
  const tickTimer = window.setInterval(tick, 500);
  const progressTimer = window.setInterval(() => {
    if (!player.media.paused && reporter) reporter.report(player.media.currentTime, "periodic");
  }, MARKTIME_INTERVAL_MS);
  const updateClock = () => {
    const now = new Date();
    clock.textContent = two(now.getHours()) + ":" + two(now.getMinutes());
  };
  updateClock();
  const clockTimer = window.setInterval(updateClock, 15000);

  // Settings → "Playback statistics".
  const showStats = toggleOn("statistic_always");
  const updateStats = () => {
    const st = player.stats();
    const host = (() => {
      try {
        return new URL(currentUrl).hostname.split(".")[0];
      } catch (e) {
        return "";
      }
    })();
    stats.textContent = [
      engine === "hlsjs" ? "hls.js" : engine === "service" ? "KinoWatcher" : "native",
      st.width ? st.width + "×" + st.height : "",
      st.bitrate ? (st.bitrate / 1e6).toFixed(1) + " Mbps" : "",
      st.bandwidth ? "bw " + (st.bandwidth / 1e6).toFixed(1) + " Mbps" : "",
      "buf " + Math.round(st.buffer) + " s",
      st.dropped !== null ? "drop " + st.dropped : "",
      host,
    ]
      .filter(Boolean)
      .join(" · ");
  };
  if (showStats) stats.classList.remove("hidden");
  const statsTimer = showStats ? window.setInterval(updateStats, 1000) : 0;

  // ---- video events ----
  let reportedStart = false;
  // True while an episode is being (re)loaded: the old source's teardown
  // fires "pause", which must not be reported against the new episode.
  let switching = true;
  player.on("playing", () => {
    switching = false;
    spinner.classList.add("hidden");
    renderPills();
    if (!reportedStart && reporter && player.media.currentTime > 5) reporter.report(player.media.currentTime, "start");
    reportedStart = true;
  });
  player.on("pause", () => {
    renderPills();
    if (stopped || ended || switching) return;
    if (reporter && player.media.currentTime > 5) reporter.report(player.media.currentTime, "pause");
    showControls(document.activeElement && controls.contains(document.activeElement) ? undefined : playBtn);
  });
  player.on("waiting", () => spinner.classList.remove("hidden"));
  player.on("canplay", () => spinner.classList.add("hidden"));
  player.on("ended", () => !ended && onEnded());
  player.on("error", () => reporter && reporter.report(player.media.currentTime, "error"));

  const onEnded = () => {
    ended = true;
    if (reporter) reporter.finish();
    if (autoNext && idx < playlist.length - 1) playIndex(idx + 1, "auto");
    else exit();
  };

  // ---- loading episodes ----
  const setTitles = () => {
    subtitle.textContent = trailer
      ? opts.label || i18n.t("trailer")
      : playlist.length > 1 || ep.season !== undefined
        ? episodeLabel(ep) + (ep.episodeTitle ? " · " + ep.episodeTitle : "")
        : "";
  };

  const startEpisode = async (startAt: number) => {
    switching = true;
    ended = false;
    reportedStart = false;
    audioApplied = false;
    capApplied = false;
    subsApplied = false;
    externalLoaded = {};
    externalActive = -1;
    startedAt = startAt;
    introSkipped = startAt > 0; // resuming mid-episode: don't jump around
    segs = null;
    hideSkip();
    setTitles();
    spinner.classList.remove("hidden");
    let url: string | null = opts.trailerUrl || null;
    if (!trailer) {
      try {
        await ensureLinks(ep);
      } catch (e) {
        log("media-links: " + e, "err");
      }
      url = streamUrl(ep, typeOverride || streamType, quality, toggleOn("ac3_default"));
      reporter = new WatchReporter(ep);
      if (isSerial(item) && item.imdb && ep.season !== undefined) {
        const forEp = ep;
        introSegments(Number(item.imdb), ep.season, ep.video).then((s) => {
          if (forEp === ep) segs = s;
        });
      }
    }
    if (!url) {
      spinner.classList.add("hidden");
      toast(i18n.t("no_link"), "error");
      return;
    }
    currentUrl = url;
    if (engine === "service" && !(await serviceAvailable())) {
      engine = fallbackEngine();
      if (engineSetting() === "service") toast(i18n.t("native_unavailable", { v: engineLabel(engine) }));
    }
    if (stopped) return;
    player.load(url, engine, startAt);
    renderPills();
  };

  const playIndex = (i: number, why: "auto" | "next" | "prev" | "outro") => {
    if (i < 0 || i >= playlist.length) return;
    if (why === "next" || why === "prev") {
      if (reporter) reporter.stop(player.media.currentTime, duration());
    }
    idx = i;
    ep = playlist[idx];
    recoveryStep = 0;
    if (why === "auto" || why === "outro") toast(i18n.t("next_x", { v: episodeLabel(ep) }));
    startEpisode(why === "auto" || why === "outro" ? 0 : resumeTime(ep));
  };

  // ---- leaving ----
  const cleanup = () => {
    if (stopped) return;
    stopped = true;
    if (reporter && !ended) reporter.stop(player.media.currentTime, duration());
    clearInterval(tickTimer);
    clearInterval(progressTimer);
    clearInterval(clockTimer);
    clearInterval(statsTimer);
    clearTimeout(hideTimer);
    clearTimeout(osdTimer);
    clearTimeout(seekTimer);
    player.destroy();
  };
  const exit = () => {
    cleanup();
    pop();
  };

  // ---- keys ----
  const onKey = (a: Action, e: KeyboardEvent): boolean => {
    const rep = repeatCount(e);
    switch (a) {
      case "back":
        if (visible) hideControls();
        else exit();
        return true;
      case "stop":
        exit();
        return true;
      case "play":
        player.media.play().catch(() => {});
        return true;
      case "pause":
        player.media.pause();
        return true;
      case "playpause":
        player.togglePlay();
        if (!visible) flash(player.media.paused ? i18n.t("paused") : "▶");
        return true;
      case "ff":
      case "rw":
        seekBy((a === "ff" ? 1 : -1) * heldStep(rep));
        return true;
      case "red":
        showControls(audioPill);
        pickAudio();
        return true;
      case "green":
        showControls(subsPill);
        pickSubs();
        return true;
      case "yellow":
        showControls(qualityPill);
        pickQuality();
        return true;
    }
    if (!visible) {
      if (a === "left" || a === "right") {
        seekBy((a === "right" ? 1 : -1) * heldStep(rep));
        return true;
      }
      if (a === "enter") {
        if (skipKind) onSkip();
        else if (toggleOn("stop_on_click")) {
          // Settings → "OK pauses playback".
          player.togglePlay();
          flash(player.media.paused ? i18n.t("paused") : "▶");
        } else showControls(playBtn);
        return true;
      }
      if (a === "up" || a === "down") {
        showControls(a === "down" ? seekbar : playBtn);
        return true;
      }
      return false;
    }
    armHide();
    if ((a === "left" || a === "right") && document.activeElement === seekbar) {
      seekBy((a === "right" ? 1 : -1) * heldStep(rep));
      return true;
    }
    return false; // default focus navigation inside the controls
  };

  // ---- start ----
  (async () => {
    // Refresh up front if the token would expire mid-film (kodi player.py).
    if (!trailer && isTokenExpired(ep.duration || 7200)) {
      try {
        await refreshToken();
      } catch (e) {
        log("Pre-playback token refresh failed: " + e, "warn");
      }
    }
    if (stopped) return;
    await startEpisode(trailer || opts.fromStart ? 0 : resumeTime(ep));
    showControls(playBtn);
  })();

  return { el, menu: false, onKey, dispose: cleanup };
}
