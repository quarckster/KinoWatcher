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

- **API** (`src/api/`, reference: [reference/api.md](reference/api.md)): the
  token is sent as `?access_token=` (see CORS below).
  - Mirror failover across `api.srvkp.com`, `api.boramoraboom.ru` and `api.service-kp.com`, remembering the last host that worked.
  - Device-code login; refresh tries `oauth2/token`, then `oauth2/device`.
  - 401 → refresh once and retry; 429 → back off and retry.
- **Streams:** `hls4` (one adaptive playlist with every quality, audio track and
  subtitle) at "best" quality, used exactly as returned. The CDN location is a
  server-side device setting (`device/{id}/settings`).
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

### CORS

- `api.srvkp.com` sends `Access-Control-Allow-Origin: *` and
  `Access-Control-Allow-Headers: *`. The wildcard never covers
  `Authorization` (Fetch spec), and Chromium 53 doesn't support the wildcard at
  all, so an `Authorization: Bearer` header would fail the preflight.
- The client therefore sends `?access_token=` with form-encoded or empty-body
  POSTs, which are CORS "simple" requests (no preflight).
- Native `<video>` HLS doesn't need CORS. hls.js and subtitle fetches need CORS
  from the CDN.

## Layout

```
webos/             appinfo.json + icons (copied into dist/)
docs/reference/    API reference and findings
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
