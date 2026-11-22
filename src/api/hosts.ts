// API mirror failover, modelled on the Android app (S4/j.java): try the
// current host, move on after a network error / timeout, HTTP >= 500, or an
// HTTP 403 that isn't JSON (a block page); remember the host that worked.

import { API_HOSTS } from "../config";
import { log } from "../log";
import { load, save } from "../storage";
import { HttpError, NetworkError } from "./http";

let current = Math.max(0, API_HOSTS.indexOf(load("api_host") || ""));

export function apiHost(): string {
  return API_HOSTS[current];
}

function isHostFailure(e: any): boolean {
  if (e instanceof NetworkError) return true;
  if (e instanceof HttpError) return e.status >= 500 || (e.status === 403 && !e.json);
  return false;
}

/** Run `fn` against each host in turn until one doesn't fail as a host. */
export async function withFailover<T>(fn: (host: string) => Promise<T>): Promise<T> {
  let lastError: any = null;
  for (let i = 0; i < API_HOSTS.length; i++) {
    const idx = (current + i) % API_HOSTS.length;
    const host = API_HOSTS[idx];
    try {
      const result = await fn(host);
      if (idx !== current) {
        log("API host switched to " + host, "warn");
        current = idx;
        save("api_host", host);
      }
      return result;
    } catch (e) {
      if (!isHostFailure(e)) throw e;
      log(host + " failed: " + String((e as Error).message || e), "warn");
      lastError = e;
    }
  }
  throw lastError;
}
