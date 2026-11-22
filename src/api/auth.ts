// OAuth2 device flow. All grants are POSTs with every parameter in the query
// string and an empty body, as in the docs, the Android app and the KP WebApp
// (no body + no custom headers = a CORS-simple request).

import { CLIENT_ID, CLIENT_SECRET } from "../config";
import { load, save } from "../storage";
import { log } from "../log";
import { withFailover } from "./hosts";
import { HttpError, request, sleep, withQuery, type Params } from "./http";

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

async function oauthPost(path: string, params: Params): Promise<any> {
  const query: Params = { client_id: CLIENT_ID, client_secret: CLIENT_SECRET };
  Object.keys(params).forEach((k) => (query[k] = params[k]));
  try {
    return await withFailover((host) => request("POST", withQuery(host + "/" + path, query), {}, { timeoutMs: 10000 }));
  } catch (e) {
    if (e instanceof HttpError && e.status === 400 && e.body && e.body.error) {
      if (EXPIRED_ERRORS.indexOf(e.body.error) !== -1) throw new AuthExpired();
      if (e.body.error === "authorization_pending") throw new AuthPending();
    }
    throw e;
  }
}

function isRateLimited(e: any): boolean {
  return e instanceof HttpError && e.status === 429;
}

/** Request a device code. Codes containing 0 or O are re-requested (Android app). */
export async function getDeviceCode(): Promise<DeviceCode> {
  for (let attempt = 0; ; attempt++) {
    let resp: any;
    try {
      resp = await oauthPost("oauth2/device", { grant_type: "device_code" });
    } catch (e) {
      if (isRateLimited(e) && attempt < 4) {
        await sleep(7000 * Math.pow(2, attempt));
        continue;
      }
      throw e;
    }
    const userCode = String(resp.user_code || "");
    if (/[0O]/.test(userCode) && attempt < 3) continue;
    return {
      code: resp.code,
      userCode,
      verificationUri: resp.verification_uri,
      interval: parseInt(resp.interval, 10) || 5,
      expiresIn: parseInt(resp.expires_in, 10) || 300,
    };
  }
}

/**
 * Poll until the user confirms the code. Resolves true on success, false if
 * `isCancelled()` turns true; throws AuthExpired when the code times out.
 */
export async function pollDeviceToken(dc: DeviceCode, isCancelled: () => boolean): Promise<boolean> {
  const deadline = Date.now() + dc.expiresIn * 1000;
  let wait = dc.interval * 1000;
  while (Date.now() < deadline) {
    await sleep(wait);
    if (isCancelled()) return false;
    wait = dc.interval * 1000;
    try {
      const resp = await oauthPost("oauth2/device", { grant_type: "device_token", code: dc.code });
      if (!resp || !resp.access_token) continue;
      storeTokens(resp);
      log("Device activated, token expires in " + resp.expires_in + "s", "ok");
      return true;
    } catch (e) {
      if (e instanceof AuthPending) continue;
      if (isRateLimited(e)) {
        wait = Math.min(2 * dc.interval, 60) * 1000;
        continue;
      }
      throw e;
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
