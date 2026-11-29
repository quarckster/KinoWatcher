# KinoWatcher

kino.watch (formerly kino.pub) client for LG webOS TVs. Target: LG 43UM7100PLB,
webOS 4.5 (Chromium 53), rooted with Homebrew Channel.

The design and behaviour follow the official kino.watch **Android TV** app
(2.26), adapted to the LG remote. References:

- [docs/reference/android-app.md](docs/reference/android-app.md): the decompiled
  Android app's API use, playback logic, screens, design tokens and remote behaviour
- [docs/reference/api.md](docs/reference/api.md): one API reference merged from
  [kinoapi.com](https://kinoapi.com/), the Android app, the "KP WebApp" PWA and
  the Kodi add-on

**Status: Phase 2 done.** Activation, home rows (as on the site), catalogue
sections, item page, seasons and episodes, the player, search, filter,
collections, TV channels, Я смотрю, history, bookmarks and settings.

## Develop (desktop Chrome)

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

## Deploy to the TV (rooted; no LG Developer Mode)

1. Homebrew Channel → Settings → enable SSH (key-based; `root@<tv-ip>`).
2. Register the TV with the webOS CLI once (it uses SSH, port 22, user root):
   ```sh
   npx ares-setup-device --add tv --info "{'host':'<tv-ip>','port':'22','username':'root','privatekey':'~/.ssh/id_rsa'}"
   ```
   Or install `out/*.ipk` with [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop).
3. `npm run package` → `out/com.kinowatcher.app_0.2.0_arm.ipk` (with the
   native player; `_all.ipk`, web app only, without the webOS toolchain)
4. `npm run deploy` (ares-install + ares-launch); `npm run inspect` opens DevTools.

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

## Remote control

| Where | Key | Action |
|---|---|---|
| Anywhere | ◀ at the left edge | side menu (sections, log out) |
| Anywhere | Back | close menu / panel, go back; on Home, press twice to exit |
| Anywhere | Blue | on-screen debug log |
| Section grid | Back deep in the grid | jump to the top |
| Episodes | Yellow | mark the focused episode watched / unwatched |
| Player, controls hidden | ◀ ▶ | seek ±10 s (holding the key speeds this up to ±60 s per step) |
| Player, controls hidden | OK | show controls, or press the Skip intro / Next episode button |
| Player, controls hidden | ▲ ▼ | show controls |
| Player, seek bar | ◀ ▶ | seek, 10 s steps growing to 60 s while held; applied 600 ms after the last press |
| Player | ⏯ ⏪ ⏩ ⏹ | play/pause, seek, stop |
| Player | Red / Green / Yellow | audio track / subtitles / quality |
| Player, controls shown | Back | hide controls (Back again exits) |

## How it works

- **API** (`src/api/`): token sent as `?access_token=` (see CORS notes).
  - Mirror failover across `api.srvkp.com`, `api.boramoraboom.ru` and `api.service-kp.com`, remembering the last host that worked.
  - Device-code login; refresh tries `oauth2/token`, then `oauth2/device`.
  - 401 → refresh once and retry; 429 → back off and retry.
- **Streams:** `hls4` (one adaptive playlist with every quality, audio track and
  subtitle) at "best" quality, **used exactly as returned**.
  - The spike's `?loc=` rewrite is gone; neither official client does it.
  - The CDN location is a server-side device setting (`device/{id}/settings`), which comes with Phase 2 settings.
- **Player** (`src/screens/player.ts`, `src/player/`):
  - Engines: KinoWatcher's native player (`native/`, a Luna service using LG's
    media pipeline; the default where it runs, tested on webOS 4.x, needs
    Homebrew Channel), hls.js (the fallback) and the built-in `<video>` HLS,
    switchable from the player.
  - Audio and subtitle choices are remembered per title. Default subtitles: a Russian forced track.
  - Next episode plays automatically.
  - Intro auto-skip and a Skip intro / Next episode button, using timings from `api2/introdb`.
  - Progress is reported on pause, start, stop and error, plus every 60 s (no two reports within 5 s). Stopping past 90 % or reaching the end marks the video watched.
- **Languages** (`src/i18n/`): English (default), Russian and Ukrainian, chosen
  in Settings → Language. `en.ts` defines the keys and TypeScript checks that
  `ru.ts` and `uk.ts` have every one. Content from kino.watch (titles, plots,
  genres) stays as the server sends it.
- **UI** (`src/ui/`, `src/nav/`):
  - A screen stack plus layers (menu, pickers, dialogs).
  - Spatial navigation: rows remember their focused card, and scrolling uses transforms.
  - Magic Remote pointer: hovering focuses an element.

## Open questions to check on the TV (on-screen log, Blue key)

| # | Question | Where it shows |
|---|---|---|
| 1 | Query-param token from `file://` | requests work at all; `device/notify sent` |
| 2 | Native HLS on webOS: audio tracks exposed? | `Native audioTracks (n)`; otherwise switch the player to hls.js |
| 2b | hls.js on the 2019 SoC: smooth at 1080p/2160p? HEVC? | `MSE codecs: hevc=…`, `hls.js FATAL …` |
| 3 | hls4 subtitles in the manifest? | `hls.js manifest: … subtitles: n` / `Native textTracks: n` |
| 4 | api2 endpoints (introdb, backdrop) reachable with CORS? | `introdb: …` / `backdrop: …` warnings |

### CORS notes

- `api.srvkp.com` sends `Access-Control-Allow-Origin: *` and
  `Access-Control-Allow-Headers: *`. The wildcard never covers
  `Authorization` (Fetch spec), and Chromium 53 doesn't support the wildcard at
  all, so an `Authorization: Bearer` header would fail the preflight.
- The client therefore sends `?access_token=` with form-encoded or empty-body
  POSTs, which are CORS "simple" requests (no preflight).
- Native `<video>` HLS doesn't need CORS. hls.js and subtitle fetches need CORS
  from the CDN.
- If the TV blocks something, a webOS JS service (Node) could proxy the API.

## Layout

```
webos/             appinfo.json + icons (copied into dist/)
docs/reference/    Android app, PWA and API findings
src/api/           http, hosts (failover), auth, client, items, watching, intro
src/nav/           remote key map, spatial focus + pointer
src/ui/            router (screens + layers), components, icons, toast
src/screens/       activation, home, sections, section, item, episodes, player, menu
src/player/        engines (native player service / hls.js / <video>), track memory, subtitles
native/            the native player (Rust): see native/README.md
src/styles/        theme (Android TV tokens), screens, player
src/dev/mock.ts    fake API for desktop development
```
