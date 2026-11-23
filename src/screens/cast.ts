// Cast & crew row on the item page (Android app: Cast row with portraits;
// a name opens a search by actor / director). Photos are served by the
// kino.watch media host under the MD5 of the person's name (Android app,
// KP WebApp); people without a photo get their initials.

import md5 from "blueimp-md5";
import { h } from "../dom";
import { t } from "../i18n";
import { listItems } from "../api/items";
import { posterCard, row } from "../ui/components";
import { deferSrc } from "../ui/lazy";
import { push } from "../ui/router";
import { gridScreen } from "./grid";
import { openItem } from "./item";

const PHOTO_HOST = "https://media.srvkp.com/actors/";
const MAX_CAST = 20;

/** "Имя Фамилия, Имя2 Фамилия2" → ["Имя Фамилия", "Имя2 Фамилия2"]. */
function names(s: any): string[] {
  return String(s || "")
    .split(",")
    .map((x) => x.trim())
    .filter(Boolean);
}

function initials(name: string): string {
  return name
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => w.charAt(0))
    .join("")
    .toUpperCase();
}

function personCard(name: string, role: "actor" | "director"): HTMLElement {
  const img = h("img.person-photo", { alt: "" }) as HTMLImageElement;
  deferSrc(img, PHOTO_HOST + md5(name) + ".jpg");
  img.addEventListener("error", () => img.classList.add("broken"));
  return h(
    "button.focusable.card.person-card",
    { onclick: () => openPerson(name, role) },
    h("div.frame", null, h("span.person-initials", { text: initials(name) }), img),
    h("div.card-title", { text: name }),
    h("div.card-sub", { text: role === "director" ? t("role_director") : "" }),
  );
}

/** Titles with this actor / director, newest first (Android app: sort=year-). */
function openPerson(name: string, role: "actor" | "director"): void {
  const params = role === "director" ? { director: name, sort: "year-" } : { actor: name, sort: "year-" };
  push(
    gridScreen<any>({
      title: name,
      tabs: [{ title: "", load: (page) => listItems(params, page) }],
      columns: 6,
      card: (it) => posterCard(it, () => openItem(it.id), "grid-card"),
      emptyText: t("section_empty"),
    }),
  );
}

/** The cast row for an item, or null when the item lists nobody. */
export function castRow(item: any): { el: HTMLElement; track: HTMLElement; cards: HTMLElement[] } | null {
  const cards = names(item.director)
    .map((n) => personCard(n, "director"))
    .concat(names(item.cast).slice(0, MAX_CAST).map((n) => personCard(n, "actor")));
  if (!cards.length) return null;
  const r = row(t("cast_row"));
  return { el: r.el, track: r.track, cards };
}
