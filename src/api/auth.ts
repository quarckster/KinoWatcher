// OAuth2 device flow. All grants are POSTs with every parameter in the query
// string and an empty body, as in the docs, the Android app and the KP WebApp
// (no body + no custom headers = a CORS-simple request).

import { CLIENT_ID, CLIENT_SECRET } from "../config";
import { load, save } from "../storage";
import { log } from "../log";
import { t } from "../i18n";
import { apiHost, withFailover } from "./hosts";
import { HttpError, NetworkError, request, retryAfterMs, sleep, withQuery, type Params } from "./http";

export class AuthExpired extends Error {
  constructor() {
    super("auth expired");
    Object.setPrototypeOf(this, AuthExpired.prototype);
  }
}

class AuthPending extends Error {
  constructor() {
    super("authorization_pending");
    Object.setPrototypeOf(this, AuthPending.prototype);
  }
}

const EXPIRED_ERRORS = ["code_expired", "authorization_expired", "invalid_refresh_token", "invalid_grant"];

export interface DeviceCode {
  code: string;
  userCode: string;
  verificationUri: string;
  interval: number;
  expiresIn: number;
}

export function accessToken(): string | null {
  return load("access_token");
}

export function hasTokens(): boolean {
  return !!load("access_token") && !!load("refresh_token");
}

export function isTokenExpired(marginSeconds = 0): boolean {
  const exp = parseInt(load("access_token_expire") || "0", 10);
  return exp < Math.floor(Date.now() / 1000) + marginSeconds;
}

export function clearTokens(): void {
  ["access_token", "refresh_token", "access_token_expire", "device_notified"].forEach((k) => save(k, null));
}

function storeTokens(resp: any): void {
  save("refresh_token", resp.refresh_token);
  save("access_token", resp.access_token);
  // Android app: expiry = now + expires_in - 60 s.
  save("access_token_expire", String(Math.floor(Date.now() / 1000) + Number(resp.expires_in) - 60));
}

// Measured from the TV (2026-11-22): the OAuth endpoints take 4–12 s to answer
// and get slower under repeated requests, and polling in quick succession
// returns HTTP 502. So: a generous timeout, and treat 5xx / timeouts / 429 as
// "try again later" rather than as failures.
const OAUTH_TIMEOUT_MS = 30000;

function mapOAuthError(e: any): any {
  if (e instanceof HttpError && e.status === 400 && e.body && e.body.error) {
    if (EXPIRED_ERRORS.indexOf(e.body.error) !== -1) return new AuthExpired();
    if (e.body.error === "authorization_pending") return new AuthPending();
  }
  return e;
}

function oauthQuery(params: Params): Params {
  if (!CLIENT_ID || !CLIENT_SECRET) throw new Error("This build has no API client credentials (see .env.example)");
  const query: Params = { client_id: CLIENT_ID, client_secret: CLIENT_SECRET };
  Object.keys(params).forEach((k) => (query[k] = params[k]));
  return query;
}

/** POST to an OAuth endpoint, failing over between API hosts. */
async function oauthPost(path: string, params: Params): Promise<any> {
  try {
    return await withFailover((host) => request("POST", withQuery(host + "/" + path, oauthQuery(params)), {}, { timeoutMs: OAUTH_TIMEOUT_MS }));
  } catch (e) {
    throw mapOAuthError(e);
  }
}

/** POST to one specific host (polling stays on the host that issued the code). */
async function oauthPostTo(host: string, path: string, params: Params): Promise<any> {
  try {
    return await request("POST", withQuery(host + "/" + path, oauthQuery(params)), {}, { timeoutMs: OAUTH_TIMEOUT_MS });
  } catch (e) {
    throw mapOAuthError(e);
  }
}

/** Server busy / slow / rate limiting: worth retrying after a pause. */
function isTransient(e: any): boolean {
  if (e instanceof NetworkError) return true;
  return e instanceof HttpError && (e.status === 429 || e.status >= 500 || (e.status === 403 && !e.json));
}

export interface DeviceCodeWithHost extends DeviceCode {
  host: string;
}

/** Request a device code, retrying a few times while the server is busy. */
export async function getDeviceCode(onRetry?: (msg: string) => void): Promise<DeviceCodeWithHost> {
  for (let attempt = 0; ; attempt++) {
    try {
      const resp = await oauthPost("oauth2/device", { grant_type: "device_code" });
      return {
        code: resp.code,
        userCode: String(resp.user_code || ""),
        verificationUri: resp.verification_uri,
        interval: parseInt(resp.interval, 10) || 5,
        expiresIn: parseInt(resp.expires_in, 10) || 300,
        host: apiHost(),
      };
    } catch (e) {
      if (!isTransient(e) || attempt >= 4) throw e;
      let wait = 5000 * Math.pow(2, attempt);
      if (e instanceof HttpError && e.status === 429) wait = Math.max(wait, retryAfterMs(e, wait));
      log("device_code: " + e + ", retry in " + wait / 1000 + "s", "warn");
      if (onRetry) onRetry(t("act_slow"));
      await sleep(wait);
    }
  }
}

/**
 * Poll until the user confirms the code. Resolves true on success, false if
 * `isCancelled()` turns true; throws AuthExpired when the code times out.
 * Transient errors (slow server, 502, 429) only slow the polling down.
 */
export async function pollDeviceToken(dc: DeviceCodeWithHost, isCancelled: () => boolean): Promise<boolean> {
  const deadline = Date.now() + dc.expiresIn * 1000;
  const base = dc.interval * 1000;
  let wait = base;
  while (Date.now() < deadline) {
    await sleep(wait);
    if (isCancelled()) return false;
    try {
      const resp = await oauthPostTo(dc.host, "oauth2/device", { grant_type: "device_token", code: dc.code });
      if (resp && resp.access_token) {
        storeTokens(resp);
        log("Device activated, token expires in " + resp.expires_in + "s", "ok");
        return true;
      }
      wait = base;
    } catch (e) {
      if (e instanceof AuthPending) {
        wait = base;
        continue;
      }
      if (!isTransient(e)) throw e;
      wait = Math.min(wait * 2, 30000);
      // A 429 is a temporary ban on the backend: never come back sooner than asked.
      if (e instanceof HttpError && e.status === 429) wait = Math.max(wait, retryAfterMs(e, wait));
      log("device_token poll: " + e + ", next poll in " + wait / 1000 + "s", "warn");
    }
  }
  throw new AuthExpired();
}

let refreshing: Promise<void> | null = null;

/**
 * Refresh the access token. The docs (and Kodi) use /oauth2/token, the
 * Android app /oauth2/device; try the former and fall back to the latter
 * unless the server says the refresh token itself is dead.
 * Throws AuthExpired (and clears tokens) when re-activation is needed.
 */
export function refreshToken(): Promise<void> {
  if (refreshing) return refreshing;
  const params = { grant_type: "refresh_token", refresh_token: load("refresh_token") || "" };
  refreshing = oauthPost("oauth2/token", params)
    .catch((e) => {
      if (e instanceof AuthExpired) throw e;
      log("oauth2/token refresh failed (" + e + "), trying oauth2/device", "warn");
      return oauthPost("oauth2/device", params);
    })
    .then((resp) => {
      if (!resp || !resp.access_token) throw new AuthExpired();
      storeTokens(resp);
      log("Token refreshed", "ok");
    })
    .then(
      () => {
        refreshing = null;
      },
      (e) => {
        refreshing = null;
        if (e instanceof AuthExpired) clearTokens();
        throw e;
      },
    );
  return refreshing;
}
