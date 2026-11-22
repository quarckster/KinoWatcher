// App-wide constants. API behaviour: see docs/reference/api.md.

export const APP_VERSION = "0.2.0";

// API hosts, tried in order. The last one that worked is remembered
// (api/hosts.ts). api.srvkp.com is the host the spike verified with CORS;
// api.boramoraboom.ru is the mirror the KP WebApp tries first; and
// api.service-kp.com is the host named in the official docs.
export const API_HOSTS = ["https://api.srvkp.com", "https://api.boramoraboom.ru", "https://api.service-kp.com"];

// The Kodi add-on's public client credentials (kodi.kino.pub). TODO: ask
// support@kino.pub for a dedicated client_id so this app shows up (and can be
// revoked) separately in the account's device list.
export const CLIENT_ID = "";
export const CLIENT_SECRET = "";

export const DEVICE_INFO = {
  title: "LG 43UM7100PLB (KinoWatcher)",
  hardware: "LG webOS TV (2019)",
  software: "webOS 4.5 / KinoWatcher " + APP_VERSION,
};

// Per-host request timeout. The Android app uses 5 s; a 2019 TV on Wi-Fi is
// slower, so allow a little more before failing over to the next mirror.
export const API_TIMEOUT_MS = 8000;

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
export const CONTROLS_TIMEOUT_MS = 3000;
export const SEEK_STEP_S = 10;
export const SEEK_COMMIT_MS = 600;
