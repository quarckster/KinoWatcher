# kino.watch API: merged reference

Combined from three sources. Where they disagree, every variant is listed.

| Tag | Source |
|---|---|
| **[docs]** | <https://kinoapi.com/> ("API 1.3"; last changelog entry 2020-11-02, so possibly stale) |
| **[apk]** | Decompiled kino.watch Android TV app 2.26, see [android-app.md](android-app.md) |
| **[pwa]** | "KP WebApp" (kpapp.link) jQuery PWA, static analysis |
| **[kodi]** | kodi.kino.pub add-on, which the spike was ported from |

No client secrets are recorded here. The app takes its client credentials at build time (`.env.local`, see `.env.example`).

## 1. Hosts

| Host | Seen in | Notes |
|---|---|---|
| `api.service-kp.com` | [docs] | Host in the documentation |
| `api.srvkp.com` | [kodi], [pwa], spike | Sends `Access-Control-Allow-Origin: *`. The spike has verified it from desktop Chrome. |
| `api.boramoraboom.ru` | [pwa] | Mirror the PWA tries **first**; probably an anti-blocking entry point for RU users |
| encrypted list | [apk] | Decoded at runtime by native `libjson.so`; can't be recovered statically |

- **Failover [apk]:**
  - 5 s timeout per host.
  - Move to the next host on a network error, HTTP ≥ 500, or an HTTP 403 whose body is **not JSON** (a block page or captive portal).
  - Remember `last_good_host`.
- **Probe [pwa]:** `GET {host}/v1/user` with no token. The host is good when it returns a CORS-readable JSON body with `status == 401` within 5 s.
- **Path roots on the same host:**
  - `v1/…` main API
  - `oauth2/device`, `oauth2/token`
  - `api2/…` [apk] extra proxy: search v1.1, backdrops, IntroDB, TVmaze
- **Images:**
  - Posters: `posters.{small,medium,big,wide}`.
  - Optional image proxy `m.<api-domain-without-first-label>` [apk]; `m.staticpop.net` [pwa].
  - Cast photos: `https://media.srvkp.com/actors/<md5(utf8 name)>.jpg` [apk][pwa].

## 2. Auth: OAuth device flow

Every grant is a `POST` with **all parameters in the query string and an empty body** [docs][apk][pwa]. With no body and no custom headers this is a CORS "simple" request, so there is no preflight.

| Step | URL | Extra params | Response |
|---|---|---|---|
| code | `oauth2/device?grant_type=device_code&client_id&client_secret` | – | `code, user_code, verification_uri, expires_in, interval` |
| poll | `oauth2/device?grant_type=device_token&…&code=` | [apk] also `username`, `timestamp` (ms) | `access_token, token_type, expires_in, refresh_token, scope` |
| refresh | [docs][kodi] `oauth2/token?grant_type=refresh_token&…&refresh_token=`<br>[apk] `oauth2/device?grant_type=refresh_token&…` | – | same as poll |

**Polling and errors:**
- `authorization_pending` (HTTP 400) means keep polling. Poll no faster than `interval` [docs]; [apk] polls every `interval + 3 s`.
- 429: [apk] honours `Retry-After`, otherwise backs off exponentially (7 → 56 s) or waits `min(2·interval, 60 s)`.
- Errors meaning "start activation again" [kodi]: `code_expired`, `authorization_expired`, `invalid_refresh_token`. [docs] only lists `invalid_client`.

**Tokens:**
- The `refresh_token` is valid for 30 days [docs].
- After a refresh **all old tokens are invalid**, so always store the new pair.
- [apk] stores expiry as `now + expires_in − 60 s` and refreshes only reactively, on the first 401 (deduplicated within 4 s). If the refresh fails it logs out.

**Code display [apk]:**
- Re-request the code if `user_code` contains `0` or `O`.
- Show a QR code for `verification_uri?code=<user_code>`.

**Token transport:**
- [docs][pwa] query parameter `access_token=<token>` on every request, POSTs included.
- [apk] `Authorization: Bearer` header only.
- In browsers the header causes a CORS preflight, and `Allow-Headers: *` never covers `Authorization`. **Use the query parameter.**

**Other notes:**
- [docs] says POSTs need a CSRF cookie. In practice token-authenticated clients (Kodi, PWA) post without one. Verify on the TV.
- `POST v1/device/notify` with form fields `title, hardware, software` should be sent after activation **and on each launch** [docs].
- Logout: `POST v1/device/unlink`, then clear the tokens [apk].

## 3. Errors

- Error body: `{"name":"Unauthorized","message":"…","code":0,"status":401}`.
- Most successful bodies carry `status: 200`.
- 401 → refresh once and retry.
- 429 → wait and retry. The rate limit itself isn't documented.

## 4. Endpoints (`/v1`, token in the query)

### User and device

| Method | Path | Params | Notes |
|---|---|---|---|
| GET | `user` | – | `user{username, reg_date, subscription{active,end_time,days}, profile{name,avatar}}` |
| GET | `device` | – | all devices (there's a per-account device limit) |
| GET | `device/info` | – | current device incl. `settings` (§7) |
| GET | `device/{id}/settings` | – | |
| POST | `device/{id}/settings` | [docs][pwa] JSON body (→ preflight!); [apk] **form** fields | [apk] always sends `streamingType=4` |
| POST | `device/notify` | form `title, hardware, software` | |
| POST | `device/unlink` | – | logout |
| POST | `device/{id}/remove` | – | |

### References

| Method | Path | Fields |
|---|---|---|
| GET | `types` | `movie, serial, 3D, concert, documovie, docuserial, tvshow` |
| GET | `genres` | `[type]` ∈ `movie, docu, music, tvshow, documovie, serial, docuserial, concert, 3d, 4k` |
| GET | `countries` | |
| GET | `languages` | |
| GET | `subtitles` | subtitle languages for the filter [apk] |
| GET | `references/server-location` | `id, location, name` |
| GET | `references/streaming-type` | `id, code, name, description` |
| GET | `references/voiceover-type` | `id, title, short_title` |
| GET | `references/voiceover-author` | `id, title, short_title` |
| GET | `references/video-quality` | `id, title, quality` |

### Items

| Method | Path | Params / notes |
|---|---|---|
| GET | `items` | `type, genre (csv), country (csv), year (Y or Y1-Y2), finished, actor, director, letter, title, conditions[] (e.g. year>=2000, kinopoisk_rating>=7, created>unix), quality, force[], sort (csv, "-"=desc; id, year, title, created, updated, rating, views, watchers, kinopoisk_rating, imdb_rating), subtitles, page, perpage=20` |
| GET | `items/fresh`, `items/hot`, `items/popular` | `type, page (0-based per docs), perpage` |
| GET | `items/{id}` | `nolinks=0`. Per [docs] the default will become `nolinks=1`, and links will then come from `media-links` |
| GET | `items/media-links` | `mid=<media id>` → `files[]{codec,w,h,quality,quality_id,file,urls{http,hls,hls2,hls4}}`, `subtitles[]` |
| GET | `items/media-video-link` | `file, type` → `{url}` |
| GET | `items/search` | `q, type, field (title, director, cast), perpage (default 40), page, sectioned` |
| GET | `items/similar` | `id` |
| GET | `items/comments` | `id` |
| GET | `items/trailer` | `id` or `sid` (the APK just uses `item.trailer.url`) |
| GET | `items/vote` | `id, like=1/0` → `voted, total, positive, negative, rating` |

### Watching

| Method | Path | Params / notes |
|---|---|---|
| GET | `watching` | `id [video] [season]` → per-episode `status, time` |
| GET | `watching/movies` | `[subscribed=1]`; started-but-unfinished movies |
| GET | `watching/serials` | `subscribed=0/1` (1 = "Я смотрю" watchlist); items have `total, watched, new` |
| GET | `watching/marktime` | `id, video, time [season]`. A missing season for a serial → 404 |
| GET | `watching/toggle` | `id [season] [video] [status]`; leaving out `video` toggles the whole season |
| GET | `watching/togglewatchlist` | `id` → `watching (bool)` |

### History (beta)

| Method | Path | Params / notes |
|---|---|---|
| GET | `history` | `page, perpage` (≤ 50) → `history[]{time, counter, first_seen, last_seen, item, media{id,number,snumber,title,thumbnail,duration}}` |
| POST | `history/clear-for-media`, `clear-for-season`, `clear-for-item` | `?id=` |

### Bookmarks

| Method | Path | Params / notes |
|---|---|---|
| GET | `bookmarks` | folders `{id, title, views, count, created, updated}` |
| GET | `bookmarks/{id}` | `page` |
| GET | `bookmarks/get-item-folders` | `item` |
| POST | `bookmarks/create` | `title` |
| POST | `bookmarks/add` | `item, folder` |
| POST | `bookmarks/remove-item` | `item [folder]` |
| POST | `bookmarks/toggle-item` | `item, folder` |
| POST | `bookmarks/remove-folder` | `folder` |

### Collections and TV

| Method | Path | Params / notes |
|---|---|---|
| GET | `collections` | `[title] sort (updated-, created-, watchers-, views-) page perpage` |
| GET | `collections/view` | `id` |
| GET | `tv` | `channels[]{id, title, name, logos{s,m}, stream (m3u8)}` |

### `api2` extras on the API host [apk]

These are not part of the official docs.

| Path | Use |
|---|---|
| `api2/v1.1/items/search?q=` | the APK's main text search (fuzzy) |
| `api2/v1.1/items/collections/{id}` | "in collections" |
| `api2/v1/backdrop/{imdb}` | backdrop URL as a plain string |
| `api2/introdb/segments?imdb_id=tt%07d&season&episode` | `{intro:{start_ms,end_ms}, outro:{…}, no_intro, no_outro}`. Cache 7 days, cache a 404 for 1 day |
| `api2/tvmaze/…` | air dates of future episodes |

## 5. Item model (main fields)

- **Item:**
  - `id, type, subtype ("multi" = multi-part movie), title ("Ru / Original"), year, cast, director, voice, plot`
  - `genres[], countries[]`
  - `duration{average,total}, quality, langs, ac3, subtitles`
  - `imdb, imdb_rating, kinopoisk, kinopoisk_rating, rating, rating_percentage, views, comments`
  - `posters{small,medium,big,wide}, trailer{id,url}`
  - `finished, advert, poor_quality, in_watchlist (= subscribed), bookmarks[], age_rating`
  - `new` (count of unwatched new episodes, in watch lists)
  - `videos[]` (movies) **or** `seasons[]{number, title, watching, episodes[]}`
- **Serial-like types:** `serial, docuserial, tvshow` [apk].
- **Episode / video:** `id (media id), number, title, thumbnail, duration, watched (-1/0/1), watching{status,time}, audios[], subtitles[], files[], ac3, tracks`.
- **File:** `codec, w, h, quality ("1080p"), quality_id, url{http,hls,hls2,hls4}`. `media-links` names it `urls`.
- **Audio:** `id, index, codec, channels, lang (rus, eng, ukr…), type{id,title,short_title}, author{id,title,short_title}`.
- **Subtitle:** `lang, shift (s), embed, url (.srt)`.
- **Watching status:** −1 not started, 0 in progress, 1 watched.
  - Resume from `watching.time` only when status is 0 [pwa]. [apk] starts from 0 when status is 1.

## 6. Streams

| Type | What it is |
|---|---|
| `hls4` | **Recommended.** Adaptive master playlist with every quality, every audio track and the subtitles [apk settings text] |
| `hls2` | One audio track, no subtitles |
| `hls` | Not adaptive |
| `http` | Plain MP4 |

**URL choice:**
- [apk] quality `best` = highest `quality_id`; for `hls4` fall back to `url.hls`. The optional `ac3default=1` query parameter makes the AC3 rendition the default.
- [pwa] always uses `files[0].url.hls4`.
- **Never rewrite the query string.** [apk][pwa] use the URL as returned. The spike's `?loc=` rewrite came from [kodi] and may break signed URLs.

**CDN location:**
- Set it server-side with `serverLocation` in the device settings (§7). It appears as `loc=` in the issued URLs.
- Speed-test hosts: `speed.{msk-static-05..07, ams-static-01..03}.cdntogo.net/speedtest/garbage.php?ckSize=100`.

**Subtitles:**
- [apk][pwa] the internal player uses the subtitle renditions in the **hls4 manifest**.
- `subtitles[].url` (SRT) is only needed for `hls2`/`hls`.
- Forced track: label starts with `RUS` and contains `Forced`.

## 7. Device settings (`device/info` → `device.settings`)

| Key | Kind | Meaning |
|---|---|---|
| `supportSsl` | checkbox `{label, value 0/1}` | |
| `supportHevc` | checkbox | |
| `supportHdr` | checkbox | |
| `support4k` | checkbox | |
| `mixedPlaylist` | checkbox | hls4 only: one playlist built from all AVC and HEVC files |
| `streamingType` | list `{type:"list", label, value:[{id,label,description,selected}]}` | ids from `references/streaming-type`; the APK always sends 4 = hls4 |
| `serverLocation` | list | ids from `references/server-location` |

Saving the settings:
- [apk] sends **all** fields as a form.
- [pwa] sends JSON `{serverLocation, support4k, supportHevc, mixedPlaylist:0, supportSsl:1}`.
- Changes take effect "within a minute" [pwa].
- On the LG 43UM7100PLB (2019): HEVC and 4K decode natively, but the panel has no real HDR. Set it up from the Settings screen.

## 8. Watch-state reporting

| Client | When marktime is sent | Thresholds / extras |
|---|---|---|
| [kodi] (spike) | on stop | ignore < 180 s; > 90 % = watched (`toggle status=1`) |
| [apk] | on pause, play-ready, stop, error and exit; skipped within 5 s of the last send | no thresholds; ≤ 1 s before the HLS end = finished. When the playlist moves on, `toggle status=1` for the **previous** episode |
| [pwa] | on pause, seeked and ended | no thresholds |

The spike also sends every 60 s, because TVs get switched off mid-film. Keep that.
