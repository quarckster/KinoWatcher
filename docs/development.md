# Development

## Desktop Chrome

```sh
npm install
cp .env.example .env.local   # then fill in the API client credentials
npm run dev          # http://localhost:5173
npm run build        # → dist/ (ES5 legacy bundle that loads from file://)
npm run typecheck
```

- `http://localhost:5173/?mock` runs against a fake API (`src/dev/mock.ts`, dev
  builds only), so no account is needed. `?mock=login` starts at the activation
  screen.
- Keyboard: arrows, Enter, Esc or Backspace = Back, Space = play/pause.
  F1–F4 stand in for the red, green, yellow and blue keys.
- To test the packaged build exactly as the TV loads it, open `dist/index.html`
  through `file://` in Chrome.

## On the TV

- `npm run package`, then `npm run deploy` (see the README for registering the
  TV); `npm run inspect` opens DevTools.
- The Blue key shows the on-screen debug log.
- The native player (`native/`) has its own notes, including its debug mode:
  [native/README.md](../native/README.md).

## Versions

Semver-style milestones: `0.y.z` while in development (minor = features,
patch = fixes), `1.0.0` at the first public release; from then on a major
version for what users must deal with (a TV or webOS version dropped,
re-activation, settings reset, a feature removed).

The version comes from git (`scripts/version.mjs`):

- A release is a tag `vX.Y.Z`. Built there with no uncommitted changes, the
  app is `X.Y.Z`.
- Any other build is a pre-release of the next minor version, so it sorts
  after the last release: `0.3.0-dev.67+g0085fff` is 67 commits after
  `v0.2.0`, at commit `0085fff` (`.dirty` with uncommitted changes). The
  real next number is chosen when releasing.
- The app shows the full version (side menu, device info sent to
  kino.watch); the native player service reports it too (`info`), and the
  app warns in its log if they differ. The IPK is named by it
  (`com.kinowatcher.app_0.3.0-dev.67+g0085fff_arm.ipk`). webOS's
  `appinfo.json` only takes `X.Y.Z`, so it carries the last release: a real
  release still installs as an update over a dev build.

To release: set `"version"` in `package.json`, commit, tag
`git tag -a vX.Y.Z -m "KinoWatcher X.Y.Z"`, then `npm run package`.

## How it works

- **API** (`src/api/`): see [The kino.watch API](#the-kinowatch-api) below.
- **Player** (`src/screens/player.ts`, `src/player/`):
  - Engines: KinoWatcher's native player (`native/`, a Luna service using LG's
    media pipeline; the default where it runs, tested on webOS 4.x, needs
    Homebrew Channel), hls.js (the fallback) and the built-in `<video>` HLS,
    switchable from the player.
  - Audio and subtitle choices are remembered per title. Default subtitles: a Russian forced track.
  - Intro skip uses timings from `api2/introdb`.
  - Progress is reported on pause, start, stop and error, plus every 60 s (no two reports within 5 s). Stopping past 90 % or reaching the end marks the video watched.
- **Languages** (`src/i18n/`): English (default), Russian and Ukrainian.
  `en.ts` defines the keys and TypeScript checks that `ru.ts` and `uk.ts` have
  every one. Content from kino.watch (titles, plots, genres) stays as the
  server sends it.
- **UI** (`src/ui/`, `src/nav/`):
  - A screen stack plus layers (menu, pickers, dialogs).
  - Spatial navigation: rows remember their focused card, and scrolling uses transforms.
  - Magic Remote pointer: hovering focuses an element.

## The kino.watch API

What the API's documentation doesn't say, learned from other clients, the
backend developers and testing on the TV.

**Hosts** (`src/api/hosts.ts`)

- Several mirror hosts serve the same backend. `src/config.ts` lists them in
  the order the backend developers recommend for clients outside Russia; the
  last one is a mirror for users in Russia.
- Move to the next host on a network error or timeout, HTTP ≥ 500, or an
  HTTP 403 whose body isn't JSON (a block page), and remember the host that
  worked. From the TV the API sometimes takes 4–12 s to answer, so the
  timeout per host is long: failing over early only adds load.
- Take image and stream URLs from API responses. The exception is cast
  photos: `actors/<md5 of the UTF-8 name>.jpg` on the media host.

**CORS**

- The API sends `Access-Control-Allow-Origin: *` and
  `Access-Control-Allow-Headers: *`. The wildcard never covers
  `Authorization` (Fetch spec), and Chromium 53 doesn't support the wildcard at
  all, so an `Authorization: Bearer` header would fail the preflight.
- The client therefore sends the token as `?access_token=` on every request,
  POSTs included (the API ignores it as a form field), with form-encoded or
  empty-body POSTs: CORS "simple" requests, no preflight.
- Native `<video>` HLS doesn't need CORS. hls.js and subtitle fetches need CORS
  from the CDN.

**Login** (`src/api/auth.ts`, OAuth device flow)

- Every grant is a POST with all parameters in the query string and an empty
  body.
- `oauth2/device` and `oauth2/token` are rate-limited and slow (4–12 s, 502 on
  rapid polling). Keep one request in flight, poll no faster than `interval`,
  and on a 429 wait `retry_after` from the body (the `Retry-After` header isn't
  readable cross-origin): the backend treats a 429 as a temporary ban.
- Refresh with `oauth2/token`; `oauth2/device?grant_type=refresh_token` also
  works, so the app falls back to it. After a refresh the old tokens are
  invalid, so always store the new pair.
- An expired access token gets a 403, not a 401, so the app refreshes before
  the expiry (stored a minute early) instead of waiting for an error.
- `code_expired`, `authorization_expired`, `invalid_refresh_token` and
  `invalid_grant` mean activating again.
- Send `device/notify` (title, hardware, software) after activation and on
  each launch.

**Streams**

- `hls4` is one adaptive playlist with every quality, audio track and
  subtitle; the app takes the "best" file (highest `quality_id`).
  `ac3default=1` makes the AC3 rendition the default.
- Use stream URLs exactly as returned. They are signed and expire after 24 h:
  a 403 means "fetch the item again", never "retry the same URL". Starting
  more than 5–7 videos in a row (trailers count) gives
  `403 user session limit reached`.
- Some titles or ISPs fail with `hls4` but play with `hls2` (one audio track,
  no subtitles in the stream; subtitles then come from the item's
  `subtitles[].url` SRT files). The player falls back to it.
- The forced subtitle track's label starts with `RUS` and contains `Forced`.

**Device settings** (`src/api/device.ts`)

- The CDN location, 4K, HEVC, HDR and the stream type are server-side
  settings of this device (`device/info` → `device.settings`); the API puts
  them into the stream links it issues. Save every field as a form (a JSON
  body needs a preflight); changes take effect within a minute.

**Watch progress** (`src/api/watching.ts`)

- `watching/marktime` needs `season` for a serial episode (404 without it).
- `watching.status` 1 means watched: start such an episode from 0, not from
  `watching.time`.

**`api2` extras** on the API hosts, not in the documentation:

- `api2/v1/backdrop/{imdb}`: a backdrop URL as plain text.
- `api2/introdb/segments?imdb_id=tt%07d&season=&episode=`: intro and outro
  times. The app caches them for 7 days, and a 404 for 1 day.

## Layout

```
webos/             appinfo.json + icons (copied into dist/)
scripts/           packaging, version
src/api/           http, hosts (failover), auth, client, items, watching, intro
src/nav/           remote key map, spatial focus + pointer
src/ui/            router (screens + layers), components, icons, toast
src/screens/       activation, home, sections, section, item, episodes, player, menu
src/player/        engines (native player service / hls.js / <video>), track memory, subtitles
src/styles/        theme, screens, player
src/dev/mock.ts    fake API for desktop development
native/            the native player (Rust): see native/README.md
```
