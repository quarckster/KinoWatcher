// Collections ("Подборки") and TV channels, like the Android app's
// CollectionsActivity and TVActivity, on the shared grid.

import { h } from "../dom";
import { t } from "../i18n";
import { load, save } from "../storage";
import { collectionItems, collections, tvChannels, type Channel, type Collection } from "../api/catalog";
import { posterCard, wideCard } from "../ui/components";
import { push } from "../ui/router";
import { gridScreen } from "./grid";
import { openItem } from "./item";
import { startLive } from "./player";

// ---- collections ----

function sortTab(key: "tab_updated" | "tab_popular" | "tab_views" | "tab_new", sort: string) {
  return {
    get title() {
      return t(key);
    },
    load: (page: number) => collections(sort, page),
  };
}

export function openCollections(): void {
  push(
    gridScreen<Collection>({
      title: t("nav_collections"),
      // Android app: sorted by updated, watchers, views or created.
      tabs: [sortTab("tab_updated", "updated-"), sortTab("tab_popular", "watchers-"), sortTab("tab_views", "views-"), sortTab("tab_new", "created-")],
      columns: 4,
      cls: "collections",
      wideSkeletons: true,
      card: (c) => wideCard(c.image, c.title, "", 0, () => openCollection(c), "collection-card"),
      emptyText: t("collections_empty"),
    }),
  );
}

function openCollection(c: Collection): void {
  push(
    gridScreen<any>({
      title: c.title,
      tabs: [{ title: "", load: (page) => (page > 1 ? Promise.resolve({ items: [], pages: 1 }) : collectionItems(c.id).then((items) => ({ items, pages: 1 }))) }],
      columns: 6,
      card: (it) => posterCard(it, () => openItem(it.id), "grid-card"),
      emptyText: t("section_empty"),
    }),
  );
}

// ---- TV ----

/** When each channel was last opened, to list recent ones first (Android app). */
function watchedAt(): { [id: string]: number } {
  try {
    return JSON.parse(load("tv_watched") || "{}") || {};
  } catch (e) {
    return {};
  }
}

function channelCard(c: Channel): HTMLElement {
  const img = h("img.channel-logo", { src: c.logo, alt: "" });
  img.addEventListener("error", () => img.classList.add("broken"));
  return h(
    "button.focusable.card.channel-card",
    {
      onclick: () => {
        const w = watchedAt();
        w[c.id] = Date.now();
        save("tv_watched", JSON.stringify(w));
        startLive(c.title, c.stream);
      },
    },
    h("div.frame", null, img),
    h("div.card-title", { text: c.title }),
  );
}

export function openTv(): void {
  push(
    gridScreen<Channel>({
      title: t("tv_title"),
      tabs: [
        {
          title: "",
          load: (page) =>
            page > 1
              ? Promise.resolve({ items: [], pages: 1 })
              : tvChannels().then((items) => {
                  const w = watchedAt();
                  return { items: items.sort((a, b) => (w[b.id] || 0) - (w[a.id] || 0)), pages: 1 };
                }),
        },
      ],
      columns: 6,
      cls: "tv",
      card: channelCard,
      emptyText: t("tv_empty"),
      reloadOnReturn: true,
    }),
  );
}
