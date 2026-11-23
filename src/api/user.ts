// The signed-in user (/v1/user): name, avatar, subscription. Fetched once
// after login; screens subscribe to show the avatar and days left.

import { log } from "../log";
import { api } from "./client";
import { t } from "../i18n";

export interface UserInfo {
  username: string;
  avatar: string;
  subscriptionActive: boolean;
  /** Whole days of subscription left (0 when inactive). */
  days: number;
}

let current: UserInfo | null = null;
const listeners: ((u: UserInfo) => void)[] = [];

export function currentUser(): UserInfo | null {
  return current;
}

/** Call `fn` with the user now (if known) and whenever it changes. Returns an unsubscribe. */
export function onUser(fn: (u: UserInfo) => void): () => void {
  listeners.push(fn);
  if (current) fn(current);
  return () => {
    const i = listeners.indexOf(fn);
    if (i !== -1) listeners.splice(i, 1);
  };
}

export function clearUser(): void {
  current = null;
}

/** Absolute http(s) avatar URL, or "" (protocol-relative URLs get https:). */
function avatarUrl(v: any): string {
  if (typeof v !== "string") return "";
  if (/^\/\//.test(v)) return "https:" + v;
  return /^https?:\/\//.test(v) ? v : "";
}

export async function loadUser(): Promise<UserInfo | null> {
  try {
    const r = await api.get("user");
    const u = r.user || {};
    const sub = u.subscription || {};
    const profile = u.profile || {};
    current = {
      username: String(u.username || profile.name || ""),
      avatar: avatarUrl(profile.avatar),
      subscriptionActive: !!sub.active,
      days: sub.active ? Math.max(0, Math.floor(Number(sub.days) || 0)) : 0,
    };
    log("User " + current.username + ", subscription " + (current.subscriptionActive ? current.days + " days left" : "inactive"), "ok");
    listeners.forEach((fn) => fn(current as UserInfo));
    return current;
  } catch (e) {
    log("user: " + e, "warn");
    return null;
  }
}

/** "43 d" / "43 дн." like the site's pill. */
export function daysLabel(u: UserInfo): string {
  return u.subscriptionActive ? t("days_short", { n: u.days }) : t("no_subscription");
}
