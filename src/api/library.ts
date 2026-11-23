// The user's own lists: "Я смотрю" (watching), history and bookmarks.
// Endpoints: docs/reference/api.md §4 (Watching, History, Bookmarks).

import { api } from "./client";

// ---- Я смотрю ----

/** Followed series ("Буду смотреть" / watchlist), with total/watched/new. */
export async function watchingSerials(): Promise<any[]> {
  const items: any[] = (await api.get("watching/serials", { subscribed: 1 })).items || [];
  // New episodes first, like the Android app's ISee screen.
  return items.sort((a, b) => (Number(b.new) || 0) - (Number(a.new) || 0));
}

/** Films (and concerts, documentaries…) started but not finished. */
export async function watchingMovies(): Promise<any[]> {
  return (await api.get("watching/movies")).items || [];
}

export async function unfollow(itemId: number): Promise<boolean> {
  return !!(await api.get("watching/togglewatchlist", { id: itemId })).watching;
}

// ---- history ----

export interface HistoryEntry {
  item: any;
  media: { id: number; number: number; snumber: number; title: string; thumbnail: string; duration: number };
  time: number;
  lastSeen: number; // unix seconds
}

export const HISTORY_PAGE = 50; // the API's maximum

export async function historyPage(page: number): Promise<{ items: HistoryEntry[]; pages: number }> {
  const r = await api.get("history", { page, perpage: HISTORY_PAGE });
  const p = r.pagination || {};
  const items: HistoryEntry[] = (r.history || [])
    .filter((e: any) => e && e.item)
    .map((e: any) => {
      const m = e.media || {};
      return {
        item: e.item,
        media: {
          id: Number(m.id) || 0,
          number: Number(m.number) || 1,
          snumber: Number(m.snumber) || 0,
          title: String(m.title || ""),
          thumbnail: String(m.thumbnail || ""),
          duration: Number(m.duration) || 0,
        },
        time: Number(e.time) || 0,
        lastSeen: Number(e.last_seen) || 0,
      };
    });
  return { items, pages: Number(p.total) || (items.length >= HISTORY_PAGE ? page + 1 : page) };
}

export function clearHistoryMedia(mediaId: number): Promise<any> {
  return api.post("history/clear-for-media?id=" + mediaId);
}

export function clearHistoryItem(itemId: number): Promise<any> {
  return api.post("history/clear-for-item?id=" + itemId);
}

// ---- bookmarks ----

export interface Folder {
  id: number;
  title: string;
  count: number;
}

function toFolder(f: any): Folder {
  return { id: Number(f.id), title: String(f.title || ""), count: Number(f.count) || 0 };
}

export async function folders(): Promise<Folder[]> {
  return ((await api.get("bookmarks")).items || []).map(toFolder);
}

export async function folderItems(folderId: number, page: number): Promise<{ items: any[]; pages: number }> {
  const r = await api.get("bookmarks/" + folderId, { page });
  const p = r.pagination || {};
  const items = r.items || [];
  return { items, pages: Number(p.total) || (items.length ? page : 0) };
}

/** Folders that contain `itemId`. */
export async function itemFolders(itemId: number): Promise<number[]> {
  return ((await api.get("bookmarks/get-item-folders", { item: itemId })).folders || []).map((f: any) => Number(f.id));
}

export async function createFolder(title: string): Promise<Folder> {
  return toFolder((await api.post("bookmarks/create", { title })).folder || {});
}

export function addToFolder(itemId: number, folderId: number): Promise<any> {
  return api.post("bookmarks/add", { item: itemId, folder: folderId });
}

export function removeFromFolder(itemId: number, folderId: number): Promise<any> {
  return api.post("bookmarks/remove-item", { item: itemId, folder: folderId });
}

export function deleteFolder(folderId: number): Promise<any> {
  return api.post("bookmarks/remove-folder", { folder: folderId });
}
