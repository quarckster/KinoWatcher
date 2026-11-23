// Reference lists and the other catalogues: genres, countries (Filter),
// collections ("Подборки") and TV channels. docs/reference/api.md §4.

import { api } from "./client";

const DAY = 24 * 3600 * 1000;

export interface Named {
  id: number;
  title: string;
}

function named(list: any[]): Named[] {
  return (list || []).map((x) => ({ id: Number(x.id), title: String(x.title || x.id) }));
}

/** Genres, optionally for one content type (genres are split by type). */
export async function genres(type?: string): Promise<Named[]> {
  const r = await api.get("genres", type ? { type } : {}, { cacheMs: DAY });
  return named(r.items).sort((a, b) => a.title.localeCompare(b.title));
}

export async function countries(): Promise<Named[]> {
  const r = await api.get("countries", {}, { cacheMs: DAY });
  return named(r.items).sort((a, b) => a.title.localeCompare(b.title));
}

// ---- collections ----

export interface Collection {
  id: number;
  title: string;
  image: string;
}

export async function collections(sort: string, page: number): Promise<{ items: Collection[]; pages: number }> {
  const r = await api.get("collections", { sort, page, perpage: 24 }, { cacheMs: 10 * 60 * 1000 });
  const p = r.pagination || {};
  const items: Collection[] = (r.items || []).map((c: any) => {
    const ps = c.posters || {};
    return { id: Number(c.id), title: String(c.title || ""), image: ps.medium || ps.big || ps.small || "" };
  });
  return { items, pages: Number(p.total) || (items.length ? page : 0) };
}

export async function collectionItems(id: number): Promise<any[]> {
  return (await api.get("collections/view", { id })).items || [];
}

// ---- TV ----

export interface Channel {
  id: number;
  title: string;
  logo: string;
  stream: string;
}

export async function tvChannels(): Promise<Channel[]> {
  const r = await api.get("tv");
  return (r.channels || [])
    .filter((c: any) => c && c.stream)
    .map((c: any) => {
      const logos = c.logos || {};
      return { id: Number(c.id), title: String(c.title || c.name || ""), logo: logos.m || logos.s || "", stream: String(c.stream) };
    });
}
