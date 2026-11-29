// kino.watch REST client. The access token always goes in the query string
// (POSTs too): the API ignores an access_token form field, and an
// Authorization header would trigger a CORS preflight that the API's
// `Allow-Headers: *` doesn't satisfy (see docs/development.md, "CORS").

import { API_TIMEOUT_MS, DEVICE_INFO } from "../config";
import { load, save } from "../storage";
import { log } from "../log";
import { AuthExpired, accessToken, isTokenExpired, refreshToken } from "./auth";
import { withFailover } from "./hosts";
import { HttpError, request, retryAfterMs, sleep, withQuery, type Params } from "./http";

let onAuthExpired: () => void = () => {};

/** Called once a 401 can't be fixed by refreshing (the user must re-activate). */
export function setAuthExpiredHandler(fn: () => void): void {
  onAuthExpired = fn;
}

interface CallOptions {
  /** Cache a GET response in memory for this long. */
  cacheMs?: number;
  /** Plain-text response (some api2 endpoints). */
  text?: boolean;
}

const cache: { [url: string]: { at: number; data: any } } = {};

export function clearCache(): void {
  Object.keys(cache).forEach((k) => delete cache[k]);
}

async function call(method: "GET" | "POST", path: string, params: Params = {}, opts: CallOptions = {}): Promise<any> {
  const cacheKey = method === "GET" && opts.cacheMs ? withQuery(path, params) : "";
  if (cacheKey) {
    const hit = cache[cacheKey];
    if (hit && Date.now() - hit.at < (opts.cacheMs as number)) return hit.data;
  }

  // Expired tokens are blocked with 403 (not 401) since 2026-08-21, so
  // refresh up front instead of waiting for a 401.
  if (isTokenExpired()) {
    try {
      await refreshToken();
    } catch (re) {
      if (re instanceof AuthExpired) onAuthExpired();
      throw re;
    }
  }

  let retried401 = false;
  for (let attempt429 = 0; ; ) {
    try {
      const data = await withFailover((host) =>
        request(method, withQuery(host + "/" + path, { access_token: accessToken() || "" }), params, {
          timeoutMs: API_TIMEOUT_MS,
          text: opts.text,
        }),
      );
      if (!opts.text && data && data.status !== undefined && Number(data.status) !== 200) {
        throw new HttpError(Number(data.status), data);
      }
      const result = data === null || data === undefined ? { status: 200 } : data;
      if (cacheKey) cache[cacheKey] = { at: Date.now(), data: result };
      return result;
    } catch (e) {
      if (e instanceof HttpError && e.status === 401 && !retried401) {
        retried401 = true;
        log(path + ": 401, refreshing token", "warn");
        try {
          await refreshToken();
        } catch (re) {
          if (re instanceof AuthExpired) onAuthExpired();
          throw re;
        }
        continue;
      }
      if (e instanceof HttpError && e.status === 429 && attempt429 < 3) {
        attempt429++;
        const wait = retryAfterMs(e, 5000);
        log(path + ": 429, retry " + attempt429 + " in " + wait / 1000 + "s", "warn");
        await sleep(wait);
        continue;
      }
      throw e;
    }
  }
}

export const api = {
  /** GET /v1/<endpoint>. */
  get: (endpoint: string, params?: Params, opts?: CallOptions) => call("GET", "v1/" + endpoint, params, opts),
  /** POST /v1/<endpoint> with a form body. */
  post: (endpoint: string, params?: Params) => call("POST", "v1/" + endpoint, params),
  /** GET /api2/<path>: the extra proxy API the Android app uses (backdrops, IntroDB, search v1.1). */
  extra: (path: string, params?: Params, opts?: CallOptions) => call("GET", "api2/" + path, params, opts),
};

/** Register this TV in the user's kino.watch device list (docs: after activation and on each launch). */
/** This TV's name in the account: renamed in Settings, else the default. */
export function deviceTitle(): string {
  return load("device_title") || DEVICE_INFO.title;
}

export async function notifyDevice(): Promise<void> {
  try {
    await api.post("device/notify", { title: deviceTitle(), hardware: DEVICE_INFO.hardware, software: DEVICE_INFO.software });
    if (!load("device_notified")) log("device/notify sent", "ok");
    save("device_notified", "1");
  } catch (e) {
    log("device/notify failed: " + String(e), "warn");
  }
}
