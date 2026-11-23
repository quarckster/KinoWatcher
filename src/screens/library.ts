// The user's lists, as in the Android app's ISee, History and Bookmarks
// screens, on the shared grid (screens/grid.ts). The yellow key acts on the
// focused card (the LG remote has no MENU key for a context menu).

import { h, two } from "../dom";
import { log } from "../log";
import { t, tn } from "../i18n";
import { episodeLabel, splitTitle } from "../api/items";
import { toggleWatchedAll } from "../api/watching";
import {
  addToFolder, clearHistoryItem, clearHistoryMedia, createFolder, deleteFolder, folderItems, folders, historyPage, itemFolders,
  removeFromFolder, unfollow, watchingMovies, watchingSerials, type Folder, type HistoryEntry,
} from "../api/library";
import { confirmDialog, pickOption, posterCard, promptDialog, wideCard } from "../ui/components";
import { icon } from "../ui/icons";
import { push } from "../ui/router";
import { toast } from "../ui/toast";
import { gridScreen, keyHint } from "./grid";
import { openItem } from "./item";

const fail = (e: any) => {
  log("library: " + e, "err");
  toast(t("error_x", { e: String(e) }), "error");
};

// ---- Я смотрю ----

export function openWatching(): void {
  const series = {
    get title() {
      return t("sec_serial");
    },
    load: (page: number) => (page > 1 ? Promise.resolve({ items: [], pages: 1 }) : watchingSerials().then((items) => ({ items, pages: 1 }))),
  };
  const movies = {
    get title() {
      return t("sec_movie");
    },
    load: (page: number) => (page > 1 ? Promise.resolve({ items: [], pages: 1 }) : watchingMovies().then((items) => ({ items, pages: 1 }))),
  };
  push(
    gridScreen<any>({
      title: t("nav_watching"),
      tabs: [series, movies],
      columns: 6,
      cls: "watching",
      card: (it) => posterCard(it, () => openItem(it.id), "grid-card", it.total ? t("watched_of", { w: it.watched || 0, t: it.total }) : undefined),
      emptyText: t("watching_empty"),
      hint: keyHint(t("hint_open"), t("hint_watching_yellow")),
      reloadOnReturn: true,
      onCardKey: (a, c) => {
        if (a !== "yellow") return false;
        if (c.item.total !== undefined) {
          // Series: stop following it (Android app: unsubscribe).
          unfollow(c.item.id)
            .then((on) => {
              if (on) return;
              c.remove();
              toast(t("watchlist_removed"));
            })
            .catch(fail);
        } else {
          // Film in progress: done with it.
          toggleWatchedAll(c.item.id)
            .then(() => {
              c.remove();
              toast(t("marked_watched"));
            })
            .catch(fail);
        }
        return true;
      },
    }),
  );
}

// ---- history ----

function fmtDate(unix: number): string {
  if (!unix) return "";
  const d = new Date(unix * 1000);
  return two(d.getDate()) + "." + two(d.getMonth() + 1) + "." + d.getFullYear();
}

function historyCard(e: HistoryEntry): HTMLElement {
  const ep = { season: e.media.snumber || undefined, video: e.media.number };
  const sub = [e.media.snumber ? episodeLabel(ep) : "", fmtDate(e.lastSeen)].filter(Boolean).join(" · ");
  const image = e.media.thumbnail || (e.item.posters && (e.item.posters.wide || e.item.posters.big)) || "";
  const progress = e.media.duration ? Math.min(1, e.time / e.media.duration) : 0;
  return wideCard(image, splitTitle(e.item.title)[0], sub, progress, () => openItem(e.item.id), "history-card");
}

export function openHistory(): void {
  push(
    gridScreen<HistoryEntry>({
      title: t("nav_history"),
      tabs: [{ title: "", load: historyPage }],
      columns: 4,
      cls: "history",
      wideSkeletons: true,
      card: historyCard,
      emptyText: t("history_empty"),
      hint: keyHint(t("hint_open"), t("hint_remove")),
      reloadOnReturn: true,
      onCardKey: (a, c) => {
        if (a !== "yellow") return false;
        const e = c.item;
        const options = [{ label: t("history_remove_episode"), value: "media" }];
        if (e.media.snumber) options.push({ label: t("history_remove_title"), value: "item" });
        pickOption(splitTitle(e.item.title)[0], options, -1, (what) => {
          const done = () => toast(t("history_removed"));
          if (what === "media") clearHistoryMedia(e.media.id).then(() => (c.remove(), done())).catch(fail);
          else clearHistoryItem(e.item.id).then(() => (c.reload(), done())).catch(fail);
        });
        return true;
      },
    }),
  );
}

// ---- bookmarks ----

function folderCard(f: Folder, onClick: () => void): HTMLElement {
  return h(
    "button.focusable.card.folder-card",
    { onclick: onClick },
    h("div.frame", null, h("span.folder-inner", null, icon("folder"), h("span.folder-count", { text: tn("items_n", f.count) }))),
    h("div.card-title", { text: f.title }),
  );
}

export function openBookmarks(): void {
  const screen = gridScreen<Folder>({
    title: t("nav_bookmarks"),
    tabs: [{ title: "", load: (page) => (page > 1 ? Promise.resolve({ items: [], pages: 1 }) : folders().then((items) => ({ items, pages: 1 }))) }],
    columns: 6,
    cls: "bookmarks",
    card: (f) => folderCard(f, () => openFolder(f)),
    leading: () => [
      h(
        "button.focusable.card.folder-card.new-folder",
        { onclick: () => askNewFolder((f) => (f ? screen.reload() : undefined)) },
        h("div.frame", null, h("span.folder-inner", null, icon("add"), h("span.folder-count", { text: t("new_folder") }))),
        h("div.card-title", { text: "" }),
      ),
    ],
    emptyText: t("bookmarks_empty"),
    hint: keyHint(t("hint_open"), t("hint_delete_folder")),
    reloadOnReturn: true,
    onCardKey: (a, c) => {
      if (a !== "yellow") return false;
      confirmDialog(t("delete_folder_confirm", { f: c.item.title }), t("delete"), () =>
        deleteFolder(c.item.id)
          .then(() => {
            c.remove();
            toast(t("folder_deleted"));
          })
          .catch(fail),
      );
      return true;
    },
  });
  push(screen);
}

function openFolder(f: Folder): void {
  push(
    gridScreen<any>({
      title: f.title,
      tabs: [{ title: "", load: (page) => folderItems(f.id, page) }],
      columns: 6,
      card: (it) => posterCard(it, () => openItem(it.id), "grid-card"),
      emptyText: t("folder_empty"),
      hint: keyHint(t("hint_open"), t("hint_remove_from_folder")),
      onCardKey: (a, c) => {
        if (a !== "yellow") return false;
        removeFromFolder(c.item.id, f.id)
          .then(() => {
            c.remove();
            toast(t("removed_from", { f: f.title }));
          })
          .catch(fail);
        return true;
      },
    }),
  );
}

function askNewFolder(done: (f: Folder | null) => void): void {
  promptDialog(t("folder_name"), "", (title) =>
    createFolder(title)
      .then((f) => {
        toast(t("folder_created"));
        done(f);
      })
      .catch((e) => {
        fail(e);
        done(null);
      }),
  );
}

/**
 * Item page "Bookmarks" button: pick a folder to add the item to (or to
 * remove it from, when it's already there), or create a new folder.
 */
export function pickBookmarkFolder(item: any): void {
  Promise.all([folders(), itemFolders(item.id)])
    .then(([list, inside]) => {
      const NEW = -1;
      const options = list.map((f) => ({ label: f.title, sub: inside.indexOf(f.id) !== -1 ? t("in_folder") : "", value: f.id }));
      options.push({ label: "+ " + t("new_folder"), sub: "", value: NEW });
      pickOption(t("nav_bookmarks"), options, -1, (id) => {
        if (id === NEW) {
          return askNewFolder((f) => {
            if (f) addToFolder(item.id, f.id).then(() => toast(t("added_to", { f: f.title }))).catch(fail);
          });
        }
        const f = list.filter((x) => x.id === id)[0];
        if (inside.indexOf(id) !== -1) removeFromFolder(item.id, id).then(() => toast(t("removed_from", { f: f.title }))).catch(fail);
        else addToFolder(item.id, id).then(() => toast(t("added_to", { f: f.title }))).catch(fail);
      });
    })
    .catch(fail);
}
