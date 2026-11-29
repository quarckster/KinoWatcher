// App-wide constants. API behaviour: see docs/reference/api.md.

// The full version (scripts/version.mjs): X.Y.Z for a release,
// X.Y.Z-dev.N+g<commit> for a development build.
export const APP_VERSION: string = __APP_VERSION__;

// API hosts, tried in order; the last one that worked is remembered
// (api/hosts.ts). Order as the kino.pub backend recommends for clients
// outside Russia (developers' chat, 2026-06-12): the canonical
// api.srvkp.com, then api.srvkp.net, then the Russian-whitelist mirror
// api.boramoraboom.ru. (api.service-kp.com from the docs is the same
// backend as srvkp.com.)
export const API_HOSTS = ["https://api.srvkp.com", "https://api.srvkp.net", "https://api.boramoraboom.ru"];

// API client credentials, given at build time (.env.local; see
// .env.example), not kept in the sources. kino.watch issues them per client
// (support@kino.pub).
export const CLIENT_ID: string = import.meta.env.VITE_KINOPUB_CLIENT_ID || "";
export const CLIENT_SECRET: string = import.meta.env.VITE_KINOPUB_CLIENT_SECRET || "";

export const DEVICE_INFO = {
  title: "LG 43UM7100PLB (KinoWatcher)",
  hardware: "LG webOS TV (2019)",
  software: "webOS 4.5 / KinoWatcher " + APP_VERSION,
};

// Per-host request timeout before failing over to the next mirror. The
// Android app uses 5 s, but measured from the TV the API sometimes takes
// 4–12 s to answer (the mirrors are the same backend, so failing over early
// only adds load).
export const API_TIMEOUT_MS = 20000;

// Playback ----------------------------------------------------------------

export type StreamType = "hls4" | "hls2" | "hls" | "http";
// hls4 = one adaptive master playlist with all qualities, audio tracks and
// subtitles (the Android app's recommended default).
export const DEFAULT_STREAM_TYPE: StreamType = "hls4";
// "best" = the file with the highest quality_id, like the Android app.
export const DEFAULT_QUALITY = "best";

// Resume points: like the Android app, report on pause / start / stop /
// error and skip reports within 5 s of the last one sent. Unlike it, also
// report every minute while playing, because people switch TVs off mid-film.
export const MARKTIME_INTERVAL_MS = 60_000;
export const MARKTIME_MIN_DELTA_S = 5;
// On stop, treat the video as watched past this share of its duration
// (Kodi default; covers people who stop during the credits).
export const WATCHED_PERCENT = 90;

// Player UI, from the Android TV app (PlayerActivity).
export const SEEK_STEP_S = 10;
export const SEEK_COMMIT_MS = 600;
