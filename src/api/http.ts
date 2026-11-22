// Thin fetch wrappers. Requests are kept CORS-"simple" (GET, or POST with a
// form-urlencoded body, no custom headers) so the browser never sends a
// preflight: api.srvkp.com answers `Access-Control-Allow-Headers: *`, which
// never covers Authorization and which Chromium 53 doesn't understand anyway.

export type ParamValue = string | number | undefined | (string | number)[];
export type Params = { [key: string]: ParamValue };

/** Form/query encoding; arrays become repeated `key[]=v` pairs. */
export function encode(params: Params): string {
  const parts: string[] = [];
  Object.keys(params).forEach((k) => {
    const v = params[k];
    if (v === undefined) return;
    if (Array.isArray(v)) {
      const key = /\[\]$/.test(k) ? k : k + "[]";
      v.forEach((x) => parts.push(encodeURIComponent(key) + "=" + encodeURIComponent(String(x))));
    } else {
      parts.push(encodeURIComponent(k) + "=" + encodeURIComponent(String(v)));
    }
  });
  return parts.join("&");
}

export function withQuery(url: string, params: Params): string {
  const qs = encode(params);
  if (!qs) return url;
  return url + (url.indexOf("?") === -1 ? "?" : "&") + qs;
}

export class HttpError extends Error {
  status: number;
  body: any;
  /** The body parsed as JSON (false = an HTML block page, captive portal…). */
  json: boolean;
  constructor(status: number, body: any, json = true) {
    super("HTTP " + status + (body && body.error ? " " + body.error : body && body.message ? " " + body.message : ""));
    this.status = status;
    this.body = body;
    this.json = json;
    // ES5 target: restore the prototype chain for instanceof.
    Object.setPrototypeOf(this, HttpError.prototype);
  }
}

/** fetch() rejected (DNS, TLS, CORS, offline) or timed out. */
export class NetworkError extends Error {
  constructor(message: string) {
    super(message);
    Object.setPrototypeOf(this, NetworkError.prototype);
  }
}

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export interface RequestOptions {
  timeoutMs?: number;
  /** Return the body as text instead of parsing JSON. */
  text?: boolean;
}

/**
 * GET: params go into the query string. POST: params become a form body; a
 * POST with no params has an empty body (the OAuth endpoints want that).
 * Chromium 53 has no AbortController, so a timed-out request is abandoned,
 * not cancelled.
 */
export function request(
  method: "GET" | "POST",
  url: string,
  params: Params = {},
  opts: RequestOptions = {},
): Promise<any> {
  let fullUrl = url;
  const init: RequestInit = { method };
  if (method === "GET") {
    fullUrl = withQuery(url, params);
  } else {
    const body = encode(params);
    if (body) {
      init.headers = { "Content-Type": "application/x-www-form-urlencoded" };
      init.body = body;
    }
  }

  const work = fetch(fullUrl, init).then(
    (resp) =>
      resp.text().then((text) => {
        let body: any = text;
        let json = false;
        if (!opts.text) {
          try {
            body = text ? JSON.parse(text) : null;
            json = true;
          } catch (e) {
            body = text;
          }
        }
        if (!resp.ok) throw new HttpError(resp.status, body, json || !!opts.text);
        return body;
      }),
    (e) => {
      throw new NetworkError(String(e && e.message ? e.message : e));
    },
  );
  if (!opts.timeoutMs) return work;
  return new Promise((resolve, reject) => {
    const t = setTimeout(() => reject(new NetworkError("timeout after " + opts.timeoutMs + " ms")), opts.timeoutMs);
    work.then(
      (v) => {
        clearTimeout(t);
        resolve(v);
      },
      (e) => {
        clearTimeout(t);
        reject(e);
      },
    );
  });
}

/**
 * How long a 429 asks us to wait. The body is `{"error":"rate_limit_exceeded",
 * "retry_after":5}` (the Retry-After header isn't readable cross-origin).
 * The backend treats a 429 as a temporary ban, so never retry sooner.
 */
export function retryAfterMs(e: HttpError, fallbackMs: number): number {
  const s = e.body && Number(e.body.retry_after);
  return s > 0 ? Math.min(s, 120) * 1000 : fallbackMs;
}
