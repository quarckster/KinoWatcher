// Reference lists for the Filter: genres and countries.
// docs/reference/api.md §4.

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
