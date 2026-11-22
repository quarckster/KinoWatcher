# kino-watch 2.26 (Android / Android TV): reference for the webOS port

Source: jadx output of `kino-watch-2.26.apk` (package `watch.kino`). Paths below are relative to
`jadx-out/sources/` (Java) or `jadx-out/resources/res/` (resources). Obfuscated classes are named
as jadx shows them (for example `S4/j.java`). Anything not read directly from code is marked **(inferred)**.

Notation: Android `dp`/`sp`. The app is a Leanback (Android TV) app; a 1080p Android TV usually runs
at xhdpi, a 960×540 dp canvas **(inferred)**. For a 1920×1080 CSS viewport on webOS, use
**1 dp = 2 CSS px**. All sizes below are in dp unless they say otherwise.

Key-code numbers used below: 4 BACK, 19 UP, 20 DOWN, 21 LEFT, 22 RIGHT, 23 DPAD_CENTER, 66 ENTER,
160 NUMPAD_ENTER, 62 SPACE, 82 MENU, 84 SEARCH, 85 PLAY_PAUSE, 87 NEXT, 88 PREVIOUS, 89 REWIND,
90 FAST_FORWARD, 100 BUTTON_Y, 126 PLAY, 127 PAUSE.

---

## 1. API

### 1.1 Base URLs and mirrors

- **API hosts are not stored in plain text.** `watch/kino/utility/b.java` calls the native
  `libjson.so` `Json.json_load(apkPath)` from `App.attachBaseContext`. That code reads an
  encrypted host list out of the APK Signing Block. `libjson` strings include "APK Sig Block 42" and
  "Cannot load API configuration for this APK". We can't recover the list without running it.
  `b.a()` returns the first host. That host is the Retrofit base URL for `ApiInterface`
  (`S4/d.java`), `OathInterface` (`S4/s.java`), `ExtraInterface` and `ExtraInterface2`
  (`S4/p.java`, `B4/f.java`). Our spike's `https://api.srvkp.com` is presumably one of these hosts
  **(inferred)**.
- Paths are relative to the host: `v1/...` (main API), `oauth2/device` (auth), and `api2/...`
  (an extra proxy API on the same host for backdrops, notifications, search v1.1, IntroDB and TVmaze).
- **Mirror failover** (`S4/j.java`, an OkHttp interceptor on every client):
  - Each request first goes to the current host. Connect, read and write timeouts are capped at
    **5 s** per attempt. On failure the interceptor tries the next hosts in turn.
  - A host counts as failed on an `IOException`, on **HTTP ≥ 500**, or on **HTTP 403 whose response
    is not JSON from that host** (a captive portal or blocking page). A JSON 403 from the API passes
    through.
  - After **3 consecutive failures** on the primary host, the host that answered becomes the active
    one (`c()`).
  - The last good host is saved in SharedPreferences `api_mirror` → `last_good_host` and restored on
    start (`f()`).
  - A hidden settings entry `current_mirror` (tap 3×) rotates the mirror by hand (`b5/k.java`,
    `S4.j.e()`).
- DNS guard (`S4/l.java`): lookups time out after 4 s. If two different hosts fail DNS, the client
  stops asking for 15 s.
- The "poster proxy" host is `m.<api-domain-without-first-label>` (`t5/AbstractC1251g.j()`). When
  the `proxy_images=yes` setting is on, poster URLs have their host swapped for it
  (`AbstractC1251g.v()`, `R4/o.java`).
- Cast photos come from `https://media.srvkp.com/actors/<md5(name)>.jpg`. The poster-proxy host is
  tried first and media.srvkp.com is the fallback (`R4/e.java`).
- Deep links: `https://kino.watch/item/view/<id>` and `.../item/view/%s/s%se%s`. The old
  `kino.pub/item/view/` form is also accepted (manifest intent filter `/item/view.*`).

### 1.2 CDN location and speed test

- **The app never rewrites stream URLs with `?loc=`.** There is no `loc=` anywhere in the DEX
  strings. The CDN location is a server-side device setting: `serverLocation` in
  `GET v1/device/info`. It is changed with `POST v1/device/{id}/settings` from Settings → "Server"
  (`b5/h.java`, `b5/b.java`). The list entries come from `settings.serverLocation.value[]` as
  `{id, label, description, selected}`.
- `SpeedtestActivity` (Settings → "Run speed test") downloads
  `https://speed.<loc>-static-0N.cdntogo.net/speedtest/garbage.php?r=<rand>&ckSize=100` (100 MB).
  `<loc>` is `msk` with N in 5–7, or `ams` with N in 1–3, picked at random (`SpeedtestActivity.c`,
  `Q4/w0.java`, `P/b.java`). The test only reports results; the user then chooses the server by hand
  **(inferred)**.
- A passive bandwidth probe (`player/AbstractC1433s.a()`) works like this:
  - During playback, `player/C1437w.onLoadStarted` watches segment hosts `*.cdntogo.net`. If a host
    label matches `[a-z]+-static-\d+` (for example `msk-static-06`), it is saved as pref
    `stream_node`.
  - At most every 600 s, on unmetered networks only, the app downloads
    `https://speed.<node>.cdntogo.net/speedtest/garbage.php?...&ckSize=100` for 5 s and stores
    `last_connection_speed_bps` and `last_connection_speed_at`. These feed the player statistics
    and ABR bandwidth hints (`player/C1430o.g()`).
- The CDN is `*.cdntogo.net` (from stream hosts) **(inferred from the regex)**.

### 1.3 Auth flow (OAuth device flow), `api/OathInterface.java`

- `client_id=android`. The client secret is hard-coded in the `@POST` annotations of
  `watch/kino/api/OathInterface.java`; it is not copied here.
- **All three grants are `POST oauth2/device` with every parameter in the query string**
  (empty body):

  | call | query |
  |---|---|
  | get code | `grant_type=device_code&client_id&client_secret` → `{code, user_code, verification_uri, interval, expires_in}` (`model/C1408s`) |
  | poll | `grant_type=device_token&client_id&client_secret&code=<code>&username=<pref user_name>&timestamp=<ms>` → `{access_token, refresh_token, expires_in}` (`model/y0`) |
  | refresh | `grant_type=refresh_token&client_id&client_secret&refresh_token=<rt>` → same as poll |

- Activation screen flow (`activity/ActivateActivity`, `Q4/CountDownTimerC0107f`,
  `F1/c.java` around line 970):
  - A device code is requested on a 7 s tick, for up to 600 s.
  - If the `user_code` contains `0` or `O`, it is thrown away and a new one is requested on the next
    tick, to avoid confusing characters.
  - HTTP 429 honours `Retry-After`. Otherwise the backoff starts at 7 s and doubles up to 56 s.
  - Other non-504 errors show a dialog: "Код ошибки сервиса: <code>".
  - On success the screen shows `verification_uri` (underlined) and `user_code`. On a TV
    (`UiModeManager` = TV) it also shows a **200×200 dp QR code** for
    `verification_uri?code=<user_code>`, plus a countdown.
- Polling (`activation/ActivationService`, a foreground service):
  - Starts after `interval` + **3 s** and polls at that rate until `expires_in` (default 300 s).
  - On 429 it waits `Retry-After`, or else `min(2×interval, 60 s)`.
  - Success means a response with a non-empty `access_token`.
- On success (`ActivationService.b`):
  - Tokens are stored with expiry = now + `expires_in` − **60 s** (`App.p` → `K/j.java`, prefs
    `login`: `token`, `refresh_token`, `expired`).
  - Then it calls `POST v1/device/notify` with `title="Android kino.watch"`,
    `hardware=<friendly model from raw/devices>`, `software="Android<RELEASE>"`.
- **Token transport: `Authorization: Bearer <token>` header** (`S4/c.java` case 0). `access_token`
  never appears in a URL.
- **Refresh is reactive only.** An OkHttp `Authenticator` (`S4/u.java` + `S4/b.java`):
  - On a 401 whose request carried the current token, it refreshes once under a lock. A refresh in
    the last 4 s is reused.
  - The request is retried with the new token.
  - A second 401 in the chain gives up.
  - If the refresh returns no body, tokens are cleared (`Q.a()`). The next screen then sees the
    empty token and opens `ActivateActivity` (for example `F1/c.java` around line 1094 in
    `TVActivity`).
  - The stored expiry is never checked proactively; no caller compares `Q.b()` with the clock.
- Logout or unlink: `POST v1/device/unlink`, then clear tokens (`b5/h.z()`, `V3/a.java` default
  branch).

### 1.4 Headers, device info and other cross-cutting behaviour

- `User-Agent: kino.watch/<versionName> device/<MODEL> os/<ver> id/<ANDROID_ID upper> username/<user_name>`
  (`t5/AbstractC1247c.y()`). It is added to every API client.
- `Accept-Encoding: gzip` with manual gunzip (`S4/c` case 1).
- A signature self-check interceptor (`S4/c` case 2) and NTP clock-skew detection (`S4/h.java`,
  servers `time.google.com`, `time.cloudflare.com`, `pool.ntp.org`):
  - If TLS validation fails, the certificate chain is checked again at NTP time. A skew over 5 min
    shows `clock_skew_message`. Not relevant on webOS.
  - The app also bundles ISRG Root X1 for old Android versions (`res/raw/isrg_root_x1`).
- No-connectivity guard: `NoConnectivityException` ("Нет интернет соединения…").
- HTTP cache (`S4/g.java`): GET list pages (`items?…page=`, `items/<shortcut>?page=`,
  `items/similar?id=`) are forced to `Cache-Control: public, max-age=600` in a disk cache
  (`okhttpcache`). `items/{id}` details are **not** cached this way.
- Error-dialog auto-retry (`S4/t.java`): when an error dialog text matches a connection error
  ("Соединение потеряно", "Ошибка соединения с сервером", "Время подключения превышено", …), its
  Retry button is clicked automatically after 3 s. That happens at most 3 times per 120 s, for up to
  600 s.
- `vote` sends `Cache-Control: no-store`.
- Debug-only hidden prefs: `test_connection` emulates timeout, 502 or 403 (`S4/e.java`) and
  `api_timing_log` logs request timings (`S4/f.java`). They are unlocked only for one developer
  `android_id` hash.
- Device APIs:
  - `GET v1/device/info` → `{status, device: {id, title, hardware, software, created, updated, last_seen, is_browser, settings}}`.
    `settings` holds `supportSsl, supportHevc, supportHdr, support4k, mixedPlaylist`, each
    `{value, label}`, and `serverLocation, streamingType`, each
    `{type, label, value:[{id,label,description,selected}]}` (`model/C1410u, C1411v, C1394i0, H0, I0`).
  - `POST v1/device/{id}/settings` (form fields) `supportSsl, supportHevc, supportHdr, support4k, mixedPlaylist, streamingType, serverLocation`.
    The app **always sends `streamingType=4`** (HLS4). Settings lets the user change only the server,
    "4K", "HEVC" and the device name (`b5/b.java`,
    `androidx/media3/exoplayer/analytics/q.java` line 264 is app code under a jadx-shuffled name).
  - Device name edits call `device/notify` again with the new title (`analytics/q.java` line 237).
  - `GET v1/device/device` (`getDevicesInfo`) exists but is unused.

### 1.5 Endpoint catalogue (`api/ApiInterface.java`, `ExtraInterface*.java`, `IntroDbClient$Api.java`)

All `v1/*` paths are relative to the API host. G = GET, P = POST, F = form-encoded body, Q = query.

| Method | Path | Params | Used by |
|---|---|---|---|
| G | `v1/user` | – | `RootActivity`, `Q4/q0` (username, subscription days, avatar) |
| G | `v1/items?perpage=20` | `type, sort, page` | catalog (`m5/e`) |
| G | `v1/items?perpage=20` | `type, genre, sort, page` | genre sections (cartoons = `genre=23`) |
| G | `v1/items?perpage=20` | `type, sort, quality, page` | "4K" sections (`quality=4k`) |
| G | `v1/items?perpage=20` | `type, page, <map: genre, sort, country, subtitles, quality, finished>, conditions[]=…` | Filter results (`m5/e`) |
| G | `v1/items/{shortcut}?perpage=20` | `type, page` | shortcut ∈ `fresh`, `popular`, `hot` |
| G | `v1/items/{id}` | – | item details (+ `HistorySyncWorker` prefetch) |
| G | `v1/items/similar` | `id` | details "Similar" row |
| G | `v1/items/comments` | `id` | comments |
| G | `v1/items/trailer` | `sid` | unused (trailer comes from `item.trailer.url`) |
| G | `v1/items/vote` | `id, like=1/0` | like/dislike (`t5/Z.java`) |
| G | `v1/items` | `actor` or `director`, `sort=year-`, `perpage=20, page` | search by person (`SearchActivity`) |
| G | `v1/items` | `title, type, perpage` | unused |
| G | `v1/items/search` | `q, field, perpage` | Android global-search provider only (`data/VideoProvider`) |
| G | `v1/watching/{movies or serials}` | `subscribed=1` [+ `page, perpage=20`] | "Я смотрю" (`ISeeActivity`, `n5/a`) |
| G | `v1/watching/marktime` | `id, video, time` or `id, season, video, time` | resume point |
| G | `v1/watching/toggle` | `id, status` / `id, video[, status]` / `id, season[, status]` / `id, season, video[, status]` | watched flags |
| G | `v1/watching/togglewatchlist` | `id` | follow/unfollow serial (`k5/b`) |
| G | `v1/history?perpage=10` | `page` | History screen (`c5/m`) |
| P | `v1/history/clear-for-media` | Q `id` (media id) | History delete (`c5/j`) |
| P | `v1/history/clear-for-item` / `clear-for-season` | Q `id` | unused |
| G | `v1/bookmarks` | – | folders |
| G | `v1/bookmarks/{id}` | `page` | folder items |
| P | `v1/bookmarks/add` / `remove-item` | F `item, folder` | |
| P | `v1/bookmarks/create` | F `title` | |
| P | `v1/bookmarks/remove-folder` | F `folder` | |
| G | `v1/collections` | `sort, page` | "Подборки" |
| G | `v1/collections/view` | `id` | collection items |
| G | `v1/genres`, `v1/countries`, `v1/subtitles` | – | Filter screen |
| G | `v1/tv` | – | TV channels |
| G | `v1/device/info`, P `v1/device/{id}/settings`, P `v1/device/notify` (F `title, hardware, software`), P `v1/device/unlink` | | see 1.4 |
| G | `api2/v1.1/items/search` | `q` | **main text search** (`SearchActivity`, `ExtraInterface2`) |
| G | `api2/v1.1/items/{id}` | – | unused here |
| G | `api2/v1.1/items/collections/{id}` | – | "in collections" on details |
| G | `api2/v1.1/notifications/{add/,delete/,}{id}` | `device_token=<FCM token>` | new-episode push (Firebase only) |
| G | `api2/v1/backdrop/{imdb}` | `kp_id` (the code passes `item.id`) | details backdrop. Response is a plain URL string (`B4/f.java` line 594, `k5/b` case 22) |
| P | `api2/v1/upload_report/{filename}` | raw body | unused |
| G | `api2/introdb/segments` | `imdb_id=tt%07d, season, episode` | intro/outro timings (see 3.6) |
| G | `api2/tvmaze/lookup/shows?imdb=tt%07d`, `api2/tvmaze/search/shows?q=`, `api2/tvmaze/shows/{id}/episodes` | | episode air dates and future episodes (`S4/z.java`, cached 1 h / 6 h / 7 d) |

Response envelope: most JSON bodies have `status` (200), and lists have
`pagination {total, current, perpage, total_items}` (`model/C1378a0`).

Catalog sections (`s5/a.java`): each top-level type has a section spinner. `sort` values end in
`-` for descending.

| Menu item | Sections → (shortcut / sort / type) |
|---|---|
| Фильмы | Все (`updated-`, type `movie`), Новинки (`fresh`), Популярные (`popular`), Горячие (`hot`), 4K (`movie&quality=4k`, `updated-`) |
| Сериалы | same five sections with `serial` |
| Мультфильмы | Все (`updated-`), Популярные (`views-`); type `""` + `genre=23` |
| 4K | Все (`updated-`), Популярные (`views-`); `&quality=4k` |
| 3D | Все, Новинки, Популярные, Горячие; type `3D` |
| Концерты | five sections; `concert` |
| Док. фильмы | five sections; `documovie` |
| Док. сериалы | four sections; `docuserial` |
| ТВ шоу | four sections; `tvshow` |

- The "anime" setting (default `yes`) hides items with genre id 25 from catalog pages, client-side
  (`m5/b.java` line 153).
- Filter (`FilterActivity`, `V4/a.java`):
  - type ∈ `movie, serial, documovie, docuserial, tvshow, concert, 3d`.
  - sort ∈ `updated, year, created, rating, views, kinopoisk_rating, imdb_rating`, with `-` or `""`
    for descending or ascending.
  - genre (comma-joined ids), country, subtitles (language), `quality=4k`, `finished=1/0`.
  - `conditions[]` such as `kinopoisk_rating>=N`, `imdb_rating<=N`, `year>=YYYY`,
    `created>unixtime` (day, week, month or quarter).

### 1.6 Error and retry summary

| Layer | Behaviour |
|---|---|
| network | per-host 5 s timeouts, failover across mirrors; 5xx or non-JSON 403 → next host |
| 401 | single synchronous refresh (4 s dedup) then retry; refresh failure → logout |
| 429 (OAuth) | `Retry-After`, else exponential backoff (7 → 56 s, or poll `min(2·interval, 60 s)`) |
| UI | error dialogs with Retry; automatic Retry for connection-type errors (3 per 2 min) |
| offline | Root opens Downloads (offline copies) or a "no internet" dialog |

---

## 2. Data model (`watch/kino/model`)

| JSON object | Class | Fields |
|---|---|---|
| Item | `K` | `id, type, subtype, title ("Ru / Original"), year, cast, director, genres[{id,title}], countries[{id,title}], voice, duration{average,total}, langs, quality, plot, imdb (int), imdb_rating, imdb_votes, kinopoisk (int), kinopoisk_rating, kinopoisk_votes, rating, rating_votes, rating_percentage, views, comments, posters{small,medium,big,wide}, trailer{id,url}, finished, advert, poor_quality, created_at, updated_at, in_watchlist, subscribed, subtitles (string), bookmarks[{id,title}], ac3, videos[], seasons[], total, watched, new, fps, age_rating` |
| Season | `g0` | `title, number, watching{status,time}, episodes[]` |
| Episode | `y` | `id, title, thumbnail, duration, tracks, number, ac3, watched, watching{status,time}, audios[], subtitles[], files[]` |
| Video (movie part) | `J0` | same as Episode |
| File | `A` | `codec, w, h, quality ("1080p"), quality_id, url{http, hls, hls2, hls4}` (`D0`) |
| Audio | `c` | `id, index, codec ("aac"/"ac3"/…), channels, lang ("rus","eng",…), type{id,title,short_title}` (for example "Многоголосый"), `author{id,title,short_title}` (studio) |
| Subtitle | `p0` | `lang, shift, embed, url` |
| Watching status | `N0` | `status` (−1 not started, 0 in progress, 1 watched **(inferred from kodi add-on)**), `time` (s) |
| Toggle result | `l0` | `status, watched, watching` |
| Watchlist result | `m0` | `status, watching (bool)` |
| Bookmark folder | `C` | `id, title, views, count, created, updated` |
| Collection | `i` | `id, title, watchers, views, created, updated, posters` |
| Comment | `l` | `id, depth, unread, deleted, message, created, rating, user{name, avatar}` |
| TV channel | `h` | `id, name, title, logos{s, m}, stream, embed, current, playlist, status` |
| User | `a`/`E0` | `user{username, reg_date, subscription{active, end_time, days}, settings, profile{name, avatar}}` |
| Vote | `M0` | `voted, total, positive, negative, rating` |
| History entry (`d5/h`) | | `counter, first_seen, last_seen, time, deleted, item{… incl. tracklist[{artists,title,url}]}, media{id, number, snumber, title, thumbnail, duration, ac3, audios, subtitles, files[{codec,file,h,w,quality,quality_id}]}` |

- **Types.** Serial-like types are `serial`, `docuserial` and `tvshow` (`AbstractC1251g.o()`). Other
  types are `movie`, `documovie`, `concert` and `3D`, with `4k` as a quality filter.
  - `subtype == "multi"` marks a multi-part movie. All its `videos` become one playlist titled
    "серия N".
  - A normal movie plays only the chosen video (`model/C1380b0`).
- **Titles.** `title` is split on `" / "` into a local and an original title (`AbstractC1251g.l()`).
- **Posters.** `posters.big` is used on grid cards with a 12 dp corner-radius transform
  (`R4/o.java`). `posters.wide` and thumbnails feed backdrops.
- **Badges** on cards and details:
  - `new` is the count of unwatched new episodes, shown as a red badge on serials.
  - The quality badge comes from the best file `quality`. HDR, AC3, CC and `age_rating` badges
    appear on details.
  - `advert` and `poor_quality` show warnings.
- **Voice-over list** for details: unique `"<author or type> (<lang ru-abbr>) ac3"` strings across
  all episodes. The abbreviations are rus→рус, ukr→укр, eng→англ, fre→фр
  (`AbstractC1251g.n()`).
- **Bookmarks, watchlist, history:**
  - Bookmarks are folders (1.5).
  - The watchlist is `in_watchlist` / `subscribed`, toggled with `togglewatchlist`.
  - "Я смотрю" shows `watching/serials` (followed serials with new episodes) and `watching/movies`.
    A spinner orders them: Сериалы/Фильмы, Фильмы/Сериалы, Фильмы, Сериалы, Последние
    (`ISeeActivity` line 600; pref `history_sorting_pos`).
  - "История" shows `v1/history`.
- **Local state** that matters for the port (`t5/AbstractC1247c.java` lines 548–616): prefs
  `playback_positions` keyed `<id>_v<video>` or `<id>_s<season>e<episode>` with suffixes `_pos`,
  `_dur`, `_sent`, `_sendseq`, `_seen`, `_seen_seq`, `_finished`. See 3.3.

---

## 3. Playback

Two players exist:

- `PlayerActivity`, the new media3/ExoPlayer player, built from `p5/*`, `a5/*` and `player/*`.
- `LegacyPlayerActivity`, the old ExoPlayer UI, opt-in with pref `legacy_player`.

`video_palyer=ask` hands the URL to an external player through `ACTION_VIEW` and reads
`position` / `end_by` back (`AbstractC1251g.x()` / `.s()`).

### 3.1 Stream URL choice (`model/O.G(files, streamType, quality, ac3, …)`)

- Preferences: `stream_type` (default **`hls4`**; also `hls2`, `hls`, `http`) and `stream_quality`
  (default **`best`**; also `1080p`, `720p`, `480p`).
- `best` picks the file with the highest `quality_id` (`AbstractC1251g.f()`). A named quality picks
  the file whose `quality` equals it. If none matches, the code falls back to the best file.
- For **`hls4`** it uses `url.hls4`, falling back to `url.hls`. If pref `ac3_auto` is on it appends
  **`ac3default=1`** (`?` or `&`) so the server marks the AC3 rendition as default.
  `hls2` uses `url.hls2`; `hls` uses `url.hls`; `http` uses `url.http`.
- **No `loc=` rewriting** (see 1.2). The URL is used as returned.
- HLS4 is one adaptive master playlist (all qualities, all audio tracks, subtitles). The settings text
  for each type:
  - "HLS4 (адаптивный, качество автоматом, все аудио, сабы - рекомендуется!)"
  - "HLS2 (одна аудиодорожка, нет сабов)"
  - "HLS (неадаптивный…)"

  (`res/values/arrays.xml` `settings_list_stream_type_titles`.)
- Player source: `HlsMediaSource` with `allowChunklessPreparation`. One `ConcatenatingMediaSource`
  holds the whole playlist (`Q4/RunnableC0102b.java` lines 150–200).
- Buffer (`p5/m.java` lines 185–225): `minBuffer = maxBuffer = 50 s × factor`. The factor is 6
  normally (300 s) and 1 for `small_buffer`, low-RAM devices, KIVI/XGIMI models or API < 26.
  `bufferForPlayback` is 1 s, 2 s after a rebuffer. The back buffer is on by default (`back_buffer`).
  The initial bandwidth estimate is 6 Mbit/s (`App.f()`).

### 3.2 Playlist, next episode and random

- `model/C1380b0` builds the playlist:
  - **Serials:** every episode of every season, in order, each with id `"<id>_s<S>e<E>"` and its
    stream URL. The start index is the requested S/E, else the first episode with
    `watching.status != 1`.
  - **Multi-part movies:** every video.
  - **Other movies:** a single entry.
- **Autoplay** (pref `next_episode`; XML default **true**, though `O.I()` reads it with default
  false):
  - ExoPlayer advances on its own.
  - On a window change, `p5/d.onPositionDiscontinuity` marks the **previous episode watched**
    (`AbstractC1251g.z()` → `watching/toggle?id&season&video&status=1`).
  - If autoplay is off, the player pauses at the start of the next item, shows the controls, and
    toasts "Автозапуск следующей серии отключен в настройках!".
- **Random episode** (details button, pref `random_episode_button`, default true): starts a random
  S/E, then `C1380b0.f()` shuffles the rest of the playlist.
- The prev/next buttons in the controller are ExoPlayer `exo_prev` / `exo_next`.

### 3.3 Resume and marktime

- **Server resume value** is `watching.time × 1000`, or 0 if `watching.status == 1` (`O.I()`,
  `C1380b0`).
- **Start position** (`AbstractC1247c.K()`) reconciles the server value with the local
  `playback_positions`:
  - If the local copy has `_finished` and the server time is 0 or within 15 s of the finish time,
    start at 0.
  - Otherwise prefer the local `_pos` unless the server value changed since the last sync
    (`_sent` / `_seen` / `_sendseq` bookkeeping). Then take the max of local and server.
- **Local save** (`AbstractC1247c.L()`): the position is dropped when it is < 5 s or within **15 s of
  the end**; otherwise `_pos` and `_dur` are stored.
- **marktime is sent from `PlayerActivity.o()`** (lines 448–485 → `AbstractC1251g.C()`):
  - Trigger points:
    - every player state change except BUFFERING (READY, play start)
    - pause (READY with `playWhenReady=false`)
    - errors (`p5/d` line 277)
    - activity stop (`PlayerActivity` line 1291)
    - exit (`l("user")`)
  - Skipped when the position is within **5 s** of the last value sent for the same video.
  - Skipped for trailers (`is_trailer`, title containing "трейлер", URL containing `/trailer/`).
  - **No 180 s "ignore at start" threshold and no periodic timer.** The 500 ms tick in `p5/m` is
    used only for end detection.
  - A movie sends `marktime?id&video&time`. An episode, or a movie with season > 0, sends
    `marktime?id&season&video&time`. Success records `_sent` locally.
- **Completion:**
  - The 500 ms tick (`com/google/common/util/concurrent/E.java` case 28 → `p5/m.i()`) treats
    position ≥ HLS-playlist duration − **1 s** as the end, which avoids HLS streams that never reach
    ENDED.
  - ENDED with position ≥ duration finishes with `end_by=playback_completion`.
  - `AbstractC1251g.s()` then sends `marktime` with the full duration and stores `_finished`.
  - Watched marking happens through `toggle … status=1` on episode change (3.2), or from the
    external-player result.
- `HistorySyncWorker` runs at most every 10 h. It fetches `watching/movies` and `watching/serials`
  and prefetches item details for the top 6.

### 3.4 Audio and subtitle selection, remembered preferences

- HLS4 audio rendition ids look like `audioN:NN. <name>` **(inferred** from the normaliser).
  `player/C1432q.h()` strips everything up to `:` and the leading `NN.` to get a comparable name.
- Track labels in the UI come from `player/C1435u`:
  - audio: `<Label or language, capitalised>, AAC|AC3 2.0|5.1|7.1, <bitrate> Mbps`
  - video: `avc|hevc, WxH, <bitrate>`
- **Preferences are remembered per item** in SharedPreferences `movie_tracks_<itemId>`, so they
  carry across all episodes of a serial:
  - `audio` = normalised track name
  - `audio_occurrence` = which of several same-named groups
  - `cc` = subtitle label, or `"disabled"`

  They are written when the user picks a track (`a5/k.java` lines 54–99) and read when the player is
  built (`p5/m.java` lines 236–262).
- If the remembered audio or subtitle is missing, a toast says "Запомненная озвучка (%s) в этом видео
  не найдена" or "Запомненные субтитры (%s) … не найдены" (`p5/d.onTracksChanged`).
- With no remembered subtitle, the selector prefers a **FORCED** text track and labels starting with
  `RUS` (`C1432q` lines 211–260) **(partly inferred**; the code is decompiled poorly).
- The internal player does **not** side-load `subtitles[].url`; it uses the subtitle renditions in the
  HLS4 manifest **(inferred**: no `SubtitleConfiguration` in app code). External players get the last
  subtitle URL as `subtitles_location` (`AbstractC1251g.x()`).
- Player options:
  - **subtitle delay** (`player_setting_subtitle_delay`)
  - a **subtitle look** editor (`AbstractC1433s` statics, prefs `subtitle_appearance`):
    - position (bottom padding 1/5/10/15/20/30 %)
    - font (sans-serif, medium, serif, monospace, condensed, casual)
    - size (0.035/0.045/0.0533/0.065/0.08/0.1 of height, default 0.0533)
    - colour (white, #ffeb3b-ish yellow `-5317`, green, cyan, pink, red)
    - brightness 30–100 % (default 80 %)
    - plate on/off, plate opacity, plate colour
  - `subtitles_design_by_system` uses the Android caption settings instead.
- Zoom or resize mode is remembered per item: `movie_zoom_<id>` → `zoom`.
- Speed menu: 0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2.

### 3.5 AC3, E-AC3 and audio processing

- `ac3_auto` adds `ac3default=1` to the HLS4 URL (3.1).
- Hidden or player-menu prefs `aac_to_ac3`, `aac_stereo` and `aac_dialog_gain` (`0/3/6` dB) are read
  by `player/C1427l` (a RenderersFactory):
  - `aac_to_ac3`: AAC is decoded and **re-encoded to AC3 with bundled FFmpeg**
    (`player/Ac3Encoder`, native `libavcodec`, `libavutil`, `libaac_ac3`, 1536 samples per frame)
    for receivers that only pass AC3 through.
  - `aac_stereo`: 5.1 is downmixed to stereo (`player/C1419d`).
  - Dialog gain: `player/C1417b`.
- `player/r.java` wraps the AudioSink and recognises passthrough formats (`audio/ac3`,
  `audio/eac3`, `eac3-joc` "EAC3 Atmos", TrueHD, DTS-HD) for status text such as
  "Звук: AAC → AC3" or "Звук: %s → PCM".
- On webOS this is out of scope. The TV's native pipeline decides; we can only prefer the AC3
  rendition through `ac3default=1` or by track choice.

### 3.6 Intro and outro skipping (IntroDB), `a5/n.java`, `model/J.java`, `r5/a.java`

- This applies only to serial episodes with `item.imdb > 0`, season ≥ 0 and episode > 0, not to
  trailers or local files.
- Request: `GET {api}/api2/introdb/segments?imdb_id=tt%07d&season=S&episode=E`, through the API
  proxy rather than introdb.app directly. Results are disk-cached for 7 days, 404s for 1 day
  (`S4/m.java`).
- Response: `{intro:{start_ms,end_ms}, outro:{start_ms,end_ms}, no_intro:bool, no_outro:bool}`.
  A segment is active while `start ≤ pos < end` and `end ≤ duration`.
- Pref `skip_intro` (default true): **auto-seek** to `intro.end_ms` once per entry, if playing.
- Pref `skip_intro_button` (default true) shows a button (`@id/skip_intro`) at the bottom-right
  (margin-end 32 dp, margin-bottom 112 dp, min-height 48 dp):
  - "Пропустить заставку" (Skip intro) inside the intro when auto-skip didn't run.
  - "Следующая серия" (Next episode) inside the outro when a next item exists.
- When the button appears and the controls are hidden on a TV, **the button takes focus**, so OK
  activates it. UP from the seek bar also reaches it.
- `introdb.app/shows/tt%07d` is only used as a link label.

### 3.7 Player overlay (`res/layout/activity_player.xml`, `exo_playback_control_view.xml`)

- **Top bar** (`#cc000000`, padding 50 dp): back arrow (45 dp), title (16 sp, 2 lines), clock
  (16 sp).
- Below it is a track-button row (padding-start 93 dp), each button only when relevant:
  - resolution badge (max 150 dp)
  - audio (max 220 dp)
  - subtitles (max 140 dp)

  These are 14 sp pills with background `bg_track_button` (see 5.4). DOWN from them goes to the
  seek bar.
- **Bottom block** (`#cc000000`):
  - Time row: position (16 sp, padding-start 30 dp), `DefaultTimeBar` (height 26 dp; played and
    scrubber colour = accent; scrubber 18 dp, 24 dp while dragging, 16 dp disabled), duration
    (16 sp, padding-end 30 dp; focusable on a TV, toggles remaining-time display, pref
    `player_remaining_time`).
  - Button row: centred, 52×52 dp round buttons with 9 dp horizontal margins, in this order:
    **Settings, Zoom, Prev, Rew-10, Repeat, Play/Pause, Fwd-10, Next, Speed, Statistics**.
- **Seek preview** above the bar: 220×124 dp frame on `#ee101010` with a time label (14 sp). It is
  fed by a low-res second stream cached in `seek_preview_stream`.
- Centre loading spinner: 80 dp.
- Statistics panel at the top-right (`bg_statistic` `#b3000000`, radius 4, text 16 sp `#99f0f0f0`)
  with graphs and an optional QR code. Pref `statistic_always`.
- Controller auto-hide: **`controls_timeout_s`**, default **3 s**. Options are 2, 3, 4, 5, 7, 10,
  15, 20 s or never (0) (`r5/a.b`). The controller does not auto-show; there are no animations
  (`animation_enabled=false`).

**Player keys** (`PlayerActivity.dispatchKeyEvent`, lines 218–272):

| Key | Controls hidden | Controls visible |
|---|---|---|
| BACK | exit player (marktime first) | hide controls |
| RIGHT | **seek +10 s** (no overlay) | normal focus move |
| LEFT | **seek −10 s**, or back by the amount still in the back buffer if > 3 s (`p5/m.b()`) | normal focus move |
| OK / ENTER | shows controls (media3 default); **play/pause** if pref `stop_on_click` | activate focused button |
| UP / DOWN | show controls (media3 default **inferred**) | focus moves; seek-bar `nextFocusUp` = audio button (or skip button), `nextFocusDown` = Play/Pause |
| seek bar focused + LEFT/RIGHT | – | scrub ±**60 s** (`setKeyTimeIncrement(60000)`) |
| PLAY_PAUSE / PLAY / PAUSE / FF / REW / NEXT / PREV | handled by media3 PlayerView: FF/REW = ±10 s (`setSeekForwardIncrementMs(10000)`), NEXT/PREV = playlist **(inferred** from media3 defaults) | same |
| OK while skip/next button focused | activates it (lines 221–225) | |

Legacy player (`LegacyPlayerActivity`, lines 1090–1123 and 1974–2037) has a better hold-to-seek. It
is worth copying:

- On the focused seek bar, each LEFT/RIGHT repeat moves the target by
  `min(6, repeatCount/4 + 1) × 10 s`, so steps grow from 10 s to 60 s while the key is held.
- The preview label updates live. The seek is committed **600 ms** after the last key.
- Other keys: SPACE = play/pause; ENTER/OK shows the controls (or play/pause with `stop_on_click`);
  89/90 = ∓10 s; 126/127 = play and pause.

---

## 4. Screens and navigation

### 4.1 Activities

| Activity | Purpose | TV relevance |
|---|---|---|
| `LaunchActivity` | splash. The logo animates from scale 0.15 / alpha 0.2 to 1.4, 250 ms decelerate, then settles (`Q4/F`). Then routes to Activate, or to the start screen from pref `start_activity` (`library` → Root, `history` → ISee, `bookmarks` → Bookmarks); handles the leanback `browse/` deep links | yes |
| `ActivateActivity` + `ActivationService` | device-code login with a QR code | yes |
| `RootActivity` | **main screen**: left drawer menu + toolbar (section spinner, Search, Filter) + poster grid | yes |
| `InfoActivity` | item details. TV layout `activity_title_details_tv`; phone layout `activity_title_details` (collapsing toolbar) | TV layout |
| `EpisodeActivity` | serial episode browser. TV layout `activity_episode_tv`: season chips, episode list, preview, tracks | yes |
| `SeasonActivity` | season list (older flow; a long-press "toggle watched" on a season) | secondary |
| `VideoActivity` | list of videos in a multi-video movie | yes |
| `PlayerActivity` / `LegacyPlayerActivity` | players | yes |
| `ISeeActivity` | "Я смотрю" grid (followed serials and movies in progress) + mode spinner | yes |
| `history/HistoryActivity` | "История" list, paged by 10, delete entry | yes |
| `SearchActivity` | text field + voice (`RECOGNIZE_SPEECH`), local search history (`search_history` prefs, `\u0001`-separated), result grid; also actor/director search via extras | yes (no voice) |
| `BookmarksActivity` / `BookmarkActivity` | folders → items; context menu: delete | yes |
| `CollectionsActivity` / `CollectionActivity` | "Подборки" grid (sort spinner) → items | yes |
| `TVActivity` | TV channel grid; sorted by last watched (`tv_channels_watched` → `ch_<id>`); plays `channel.stream` | yes |
| `FilterActivity` | advanced filter form (spinners), returns to Root | yes |
| `SettingsActivity` (`b5/k` fragment) | preferences | partly |
| `SpeedtestActivity` | CDN speed test | optional |
| `CommentsActivity` | comments list | optional |
| `download/DownloadsActivity` + `HlsDownloadService` | offline HLS downloads | **skip** (phone and storage) |
| `screensaver/ScreensaverService` | DreamService with Apple, Jetson, Robin aerial videos | skip |
| `recommendations/*` | Android TV home channels / Watch Next | skip |
| `messages/MyFirebaseMessagingService` | push for new episodes | skip |

### 4.2 Main menu (drawer, `res/menu/drawer_view.xml`, `RootActivity.onNavigationItemSelected`)

1. Group 1: **Я смотрю**, **Закладки**, **История**, **Загрузки**.
2. Group 2 (catalog types): **Фильмы**, **Сериалы**, Мультфильмы, 4K, 3D, Концерты, Док. фильмы,
   Док. сериалы, ТВ шоу. Pref `menu_items` (multi-select: `mult, 4k, 3d, concert, doc_film,
   doc_serial, tv_show, tv`, all on by default) hides entries.
3. Group 3: **Подборки**, **ТВ**, **Настройки**.
4. Group 4: version label.

The header shows the logo "kino" (`#00a3ff`) + "watch" (`#ffffff`), 23 sp sans-serif-black,
letter-spacing 0.04, and below it the user avatar (46 dp circle, 1.5 dp `#33ffffff` ring) with the
username (13.5 sp, sans-serif-medium).

There are **no home "rows"**. Root is one paged **grid** for the chosen type plus section. The type
and section are saved as `type_spinner` / `pos_spinner`. Rows exist only on the details page
(Cast, Similar).

### 4.3 Item details (TV), `activity_title_details_tv.xml`, `Z4/k.java`, `Z4/d.java`

- Backdrop: a full-screen `centerCrop` image from `api2/v1/backdrop`, falling back to a blurred
  thumbnail or the `bg_details_backdrop_default` gradient. As the page scrolls, the backdrop fades to
  alpha 0.25 over 360 dp (`androidx/media3/common/n.java` line 51).
- Info panel (width 520 dp, padding-start 48 dp, padding-top 40 dp) is sized to fill the screen
  above the action row (`J4/RunnableC0082p` case 8), so the first view is info plus buttons. It
  holds:
  - status pill ("Завершён" / "Выходит")
  - title 34 sp bold, 2 lines
  - original title 16 sp
  - ratings row (IMDb, КП, site; 16 sp bold with star icons)
  - meta line (`year · countries · N сез. · HH:MM`, 15 sp)
  - badges (quality, HDR, AC3, CC, age)
  - genres 14 sp
  - description 16 sp, 4 lines, focusable with a focus frame; OK expands it
  - warnings (13 sp `#ff7043`)
- Actions row (initial focus = **Watch** via `<requestFocus/>`):
  - **Смотреть / Смотреть · S1 E2 / Продолжить · 1 ч. 05 мин.**
  - Сезоны / Сезоны и серии / Видео → EpisodeActivity or VideoActivity
  - random episode (icon)
  - like / dislike (icons, selected state = accent)
  - Трейлер (plays `trailer.url` in PlayerActivity with `is_trailer`)
  - download (icon)
  - watched toggle (icon; marks all seasons or videos watched)
  - bookmark (icon; folder dialog)

  A hint line (13 sp) under the row names the focused icon button (`Q4/H`). LEFT on the first button
  and RIGHT on the last are blocked (`nextFocusLeft` / `nextFocusRight` point at self).
- Below, scrollable:
  - "О фильме" card (radius 16, padding 20; directors | voice-overs)
  - extra buttons: Подборки, Комментарии
  - **Cast** row (140×186 dp portraits, radius 10)
  - **Similar** row (140×208 dp posters, radius 12, rating pill)

  Row titles are 20 sp bold, margin-start 48 dp, margin-top 24 dp. Row padding is 42 dp at the sides
  and 20 dp vertically. The cast name opens a search by actor; directors open a director search.

### 4.4 Episodes (TV), `activity_episode_tv.xml`, `EpisodeActivity`

- Background gradient `#173d45 → #36534d → #555442` (left → right); the backdrop sits on top at
  alpha 0.12. Padding is 40 dp horizontal, 24 dp vertical.
- Header: show title 28 sp bold white, original title 17 sp `#c9dbde`.
- Left column (weight 1.25):
  - **season chip strip**: horizontal, with ◂ ▸ scroll arrows (24 dp circles); chips wrap around
    with LEFT/RIGHT
  - header text 14 sp `#d5e3e5`
  - **episode list**: 56 dp rows, 3 dp gaps
- Right column (weight 1, margin-start 48 dp): episode preview image (future episodes get a
  `#cc000000` overlay with an air date), then "Дорожки" (track list, 12 sp) and "Субтитры" (12 sp).
- Pref `episode_compact_mode`: in compact mode LEFT/RIGHT change the season and UP at the top of the
  list focuses the selected chip. Otherwise UP at the top wraps to the bottom and DOWN at the bottom
  wraps to the top (`Q4/ViewOnKeyListenerC0117p` case 0).
- Context menu (MENU key or long-press): play with…, toggle watched, download.

### 4.5 Settings (`res/xml/preferences_settings.xml`) with keys and defaults

| Category | Key | Default | Notes |
|---|---|---|---|
| Device | `device_name` | from server | edits call device/notify |
| | `server` | selected `serverLocation` | → `device/{id}/settings` |
| | `speedtest` | – | opens SpeedtestActivity |
| | `download_storage` | internal | skip |
| | `device_settings` (multi) | from server | values `4k`, `hevc` |
| | `unlink_device` | – | `device/unlink` + logout |
| App | `start_activity` | `library` | `library`, `history`, `bookmarks` |
| | `accent_color` | `yellow` | `yellow`, `gray`, `blue` |
| | `menu_items` | all | `mult, 4k, 3d, concert, doc_film, doc_serial, tv_show, tv` |
| | `indicator` | `random` | loading-spinner style (skip) |
| | `anime` | `yes` | hide genre 25 from the catalog |
| | `proxy_images` | `no` | use the `m.<domain>` image proxy |
| Screensaver | `screensaver_delay` 1, `screensaver_sources` all, `screensaver_duration` 3, `screensaver_quality` 1080, `screensaver_clock` true | | skip |
| Player | `video_palyer` | `internal` | `internal`, `ask` |
| | `stream_quality` | `best` | `best`, `1080p`, `720p`, `480p` |
| | `stream_type` | `hls4` | `hls4`, `hls2`, `hls` |
| | `small_buffer` | false | |
| | `back_buffer` | true | |
| | `legacy_player` | false | |
| | `afr` | false | auto frame rate (the code reads default true in one place) |
| | `ac3_auto` | false | `ac3default=1` |
| | `next_episode` | true | autoplay next |
| | `random_episode_button` | true | |
| | `skip_intro_button` | true | |
| | `skip_intro` | true | auto-skip |
| | `stop_on_click` | false | OK = play/pause |
| | `statistic_always` | false | |
| | `swipe_off` | false | touch only |
| | `max_brightness` | false | phone only |
| | `subtitles_design_by_system` | false | |
| Hidden / player menu | `controls_timeout_s` 3, `player_remaining_time` false, `aac_to_ac3` false, `aac_stereo` false, `aac_dialog_gain` "0", `episode_compact_mode` false | | |
| Debug | `test_connection` off, `test_player_error`, `api_timing_log`, `current_mirror`, `current_mirror_proxy` | | dev only |

---

## 5. Design (rebuild as CSS)

### 5.1 Colour tokens (`res/values/colors.xml`, `styles.xml`)

```css
:root {
  /* accent palettes: theme attrs appAccentColor / appOnAccentColor / appOnAccentRowColor */
  --accent: #ffc800;            /* yellow (default) = details_accent */
  --on-accent: #111111;         /* details_on_accent */
  --on-accent-row: #26343c;     /* text on a focused episode row */
  /* gray palette:  --accent:#e0e0e0; on-accent #111111; on-accent-row #26343c */
  /* blue palette:  --accent:#2b5278; on-accent #ffffff; on-accent-row #c4c9cc */

  --details-bg: #1e1e1e;          /* details window bg */
  --surface: #2a2a2a;             /* cards (details_surface) */
  --surface-high: #363636;        /* chips, badges (details_surface_high) */
  --stroke: #434343;              /* dividers (details_stroke) */
  --text-1: #ffffff;              /* details_text_primary */
  --text-2: #b0ada8;              /* details_text_secondary */
  --text-3: #6b6a67;              /* details_text_tertiary */
  --warning: #ff7043;             /* details_warning */
  --star: #ffc800;  --star-kp: #ff6600;

  --app-bg: #191b1b;              /* colorPrimary / toolbar */
  --app-bg-dark: #212121;         /* colorPrimaryDark */
  --window-bg: #303030;           /* AppCompat dark default (material_grey_850) under content */
  --content-dim: rgba(0,0,0,.5);  /* #7f000000 layer over the grid */
  --gray: #9e9e9e;                /* colorAccent (legacy widgets, spinners) */
  --text-secondary-legacy: #7e8486;
  --selection: #ffffff;           /* colorSelection: focus ring on grid cards */
  --negative-focused: rgba(102,104,105,.565); /* #90666869 player button focus fill */
  --counter: #7893ab;
  --unwatched-bg: #e50914; --unwatched-stroke: #ff3838;
  --quality-badge-bg: rgba(0,0,0,.533);  /* #88000000 */
  --error-red: #d32f2f;           /* offline banner, colorWarning */
  --orange: #ffab40;
  --stat-text: rgba(240,240,240,.6);  /* #99f0f0f0 */
  --nav-text: #cbd5e1;  --nav-text-focus: #ffffff;
  --logo-kino: #00a3ff;
}
```

### 5.2 Typography

- Fonts: Roboto everywhere (`sans-serif`, `sans-serif-medium`, `sans-serif-black` for the logo), plus
  `res/font/roboto_medium_numbers.ttf` for digits.
- Common sizes in app layouts: 14 sp (×33), 16 sp (×20), 13 sp, 12 sp, 18 sp, 15 sp, 20 sp, 11 sp,
  17 sp, 34 sp (details title), 28 sp (episodes title), 22 sp, 23 sp (logo).
- Named styles:

  | Style | Spec |
  |---|---|
  | `TextAppearance.Tv.RowTitle` | 20 sp bold, white, margin-top 24, start 48 |
  | `Widget.Tv.Button` | 16 sp bold, height 44, padding 18/20, icon gap 8, margin-end 12 |
  | `Widget.Tv.Badge` | 12 sp bold `--text-2` on `--surface-high`, radius 6, padding 8×3 |
  | `Widget.Tv.Rating` | 16 sp bold + star icon, gap 4 |
  | `NavMenuItemTextAppearance` | 14 sp, ALL CAPS, letter-spacing 0.02 |
  | dialogs | title 16 sp bold, body 14 sp, buttons 14 sp, min-height 48 |
  | grid card | title `textAppearanceMedium` (18 sp) white, 2 lines, centred; subtitle 13 sp auto-sized 10–13 sp, `darker_gray` → `#7e8486` when selected |

### 5.3 Sizes and shapes

- **Catalog grid** (`gui/catalog/CatalogGridView`):
  - Columns = `floor((width + 6) / (150 + 6))`, with 6 dp spacing; about 6 columns on a 960 dp
    screen.
  - Cell padding is 5 dp, and the poster has 5 dp inner padding.
  - Poster = `posters.big` at its natural aspect (fitXY, adjustViewBounds), which is about 2:3
    **(inferred)**. Corners are 12 dp.
  - Badges:
    - unwatched count: top-right, red pill radius 10, 13 sp bold white, padding 7×2
    - quality: top-left, `#88000000`, 14 sp, padding 8×2
- Other grids (ISee, TV, Collections, Search): `GridView` `columnWidth=150dp`, `auto_fit`.
- Similar card: 140×208 (≈ 2:3), radius 12, margin 6. Rating pill: radius 8, `#cc1e1e1e`, 12 sp
  bold. Title 14 sp (`--text-2` → `--text-1` when focused). Year 13 sp `--text-3`.
- Cast card: 160 wide; photo 140×186 (3:4), radius 10, 4 dp padding inside the focus ring; name
  14 sp, 2 lines.
- Details buttons: pill 44 high, radius 22; icon buttons 44×44 circles, 10 dp padding.
- Episode row: height 56, padding 12×7, radius 12. Number 32 wide 17 sp bold; quality badge 11 sp
  bold (outline 1 dp, radius 4, min-width 38); title 17 sp bold; duration 15 sp; progress ring 18
  (stroke 9 % of size; filled pie for progress).
- Season chip: radius 22, padding 16×8, 14 sp bold, min-width 48, gap 10.
- Drawer: width 300.
- Dialogs: fixed width 320, radius 18, background `--surface` with a 1 dp `--surface-high` border,
  dim 0.35, padding 36.
- Player: round buttons 52, track pills radius 5, skip button min-height 48 with padding 20.
- Activation QR: 200×200.

### 5.4 Focus, selection and pressed states (`res/drawable`, `res/color`)

| Element | Rest | Focused | Other |
|---|---|---|---|
| Grid card (`item_background_round` on `@id/relative_layout`) | transparent, radius 12 | **3 dp white stroke**, radius 12 | pressed/selected same |
| Grid card motion (`R4/o.a()`) | scale 1 | **scale 1.08**, elevation 8, **180 ms** ease-in-out (AccelerateDecelerate), pivot centre | – |
| Grid card "glow" (`t5/C1249e`, `AbstractC1251g.t(view, 12dp, 3dp)`) | none | after **5 s** of focus, a 3 dp rounded stroke with a rotating sweep gradient `#4285F4 → #EA4335 → #FBBC05 → #34A853 → #4285F4` sweeps 360° in 1 s (fade 120 ms in and out); repeats every 6 s | – |
| Grid title (`PosterTitleTextView`) | 2-line ellipsis | if it overflows, scrolls vertically after 700 ms over `max(2200, heightDp × 65)` ms | – |
| Generic TV card focus (`t5/AbstractC1247c` ~840–871) | scale 1 | scale **1.08** (or 1.02 for full-width items, or the parent's `tag_focus_scale`), translationZ 10, 180 ms | – |
| `fg_tv_focus_frame` (similar posters, description, player duration) | transparent | 3 dp **accent** stroke, radius 12 | fade 120 ms |
| `bg_tv_button` (details pills) | fill `#26ffffff`, radius 22 | fill **accent**, text/icon `--on-accent` (`tv_button_content`) | selected text = accent; fade 120 ms |
| `bg_tv_icon_button` | `#26ffffff` circle | accent circle, icon `--on-accent` | fade 120 ms |
| `bg_tv_vote_button` | `#26ffffff` circle | accent | selected (voted) = accent |
| `bg_tv_avatar_ring` (cast) | none | 3 dp accent stroke, radius 12 | fade 120 ms |
| `bg_tv_card` (about card) | `--surface`, radius 16 | + 3 dp accent stroke | – |
| `bg_season_chip` | `--surface-high` | accent fill + **3 dp white stroke** | selected (current season) = accent fill; text `--on-accent`; no fade |
| `episode_row_selector` | transparent | **accent fill**, radius 12; text `--on-accent-row` | activated/selected/pressed = same; no fade |
| `nav_item_selector` (drawer, inset 12 × 3) | transparent; text `#cbd5e1` | fill `#1fffffff`, 1.5 dp `#66ffffff` stroke, radius 14; text white | pressed+focused `#33ffffff` / `#ffffff` stroke; pressed `#29ffffff` / `#80ffffff` |
| `dialog_item_selector` (dialog rows and buttons, inset 8) | transparent | accent fill + 2 dp white stroke, radius 12; text `--on-accent` | pressed: accent fill, no stroke |
| `bg_player_round_button` | transparent circle | fill `#90666869` + 2 dp white stroke | pressed = same |
| `bg_track_button` / `bg_resolution_badge` | `#b3000000`, 1.5 dp `#616161`, radius 5 | `#cc000000`, **3 dp white** stroke | – |
| `search_bg` (player Retry, search) | – | `#9e9e9e` radius 5 | – |
| `search_history_selector` | transparent | `#90666869` | – |
| Toolbar spinner / header (`AbstractC1251g.a(view, 8f)`) | – | animated glow border (as above) with 8 dp radius, 2.5 dp stroke | – |

### 5.5 Gradients, scrims, backgrounds

- `bg_tv_scrim_start` (details): horizontal, `--details-bg` at the left → `#cc1e1e1e` at 45 % →
  transparent at the right. In CSS:
  `linear-gradient(90deg,#1e1e1e 0%,rgba(30,30,30,.8) 45%,rgba(30,30,30,0) 100%)`.
- `bg_tv_scrim_bottom`: a 260 dp bar at the bottom, `#1e1e1e` → transparent upwards.
- `bg_details_scrim_top` (phone): `#b3000000 → #66000000 → transparent` top-down.
  `bg_details_scrim_bottom`: `transparent → #e61e1e1e → #1e1e1e`.
- `bg_details_backdrop_default`: linear 315° `#2b405c → #14202f`, plus radial
  `#4d5f86b0` at (75 %, 30 %, r 75 %) and radial `#3340305a` at (20 %, 85 %, r 60 %).
- `nav_glass_card_bg` (drawer): vertical `#cc0d182a → #cc09101c → #cc050912` + 1.5 dp
  `#4d7eb2ea` right edge.
- `episode_screen_background`: `linear-gradient(90deg,#173d45,#36534d,#555442)`.
- Player bars: `#cc000000`. Centre info boxes `#88000000`, radius 4.
- Watched overlay on episode thumbnails: `#99000000`, radius 12.
- Offline banner: `#d32f2f`, 16 sp bold white.

### 5.6 Layout structure of the main screens

- **Root:**
  - left drawer (300 dp, glass gradient), closed by default
  - toolbar (height `actionBarSize`, `--app-bg`): section **Spinner** on the left, **Search** and
    **Filter** icons on the right
  - below it, a full-width poster grid on a 50 % black layer, 5 dp margin, 6 dp padding
  - loading indicator: AVLoadingIndicator "ThreeBounce", grey
- **Details (TV):** full-bleed backdrop with left and bottom scrims; content in a vertical scroll;
  first screen = info panel (left 520 dp) + action row at the bottom; then cards and rows. See 4.3.
- **Episodes (TV):** two columns. See 4.4.
- **Player:** see 3.7.
- **Activation:** centred column: message, URL (underlined), message, **code**, 200 dp QR, warning.

---

## 6. Remote and D-pad behaviour

**Root grid** (`RootActivity.dispatchKeyEvent` lines 155–290, `CatalogGridView`):

- Initial focus is the grid's first item (`setNextFocusUpId(spinner)`; the spinner's
  `nextFocusDown` = grid).
- UP or DOWN is **ignored while the grid is still scrolling**, which prevents skipped rows.
- UP in the first row focuses the toolbar. Columns in the left half go to the section spinner; the
  right half goes to Search, then Filter.
- LEFT in column 0 **opens the drawer**. RIGHT while the drawer is open closes it.
- Toolbar keys:
  - DOWN returns to the grid (to item 0 if nothing is selected).
  - LEFT/RIGHT move spinner ↔ Search ↔ Filter. LEFT from the spinner opens the drawer.
  - OK on the spinner opens its dropdown, on Search opens SearchActivity, on Filter opens
    FilterActivity.
- MENU (82) or BUTTON_Y (100) on a focused card opens the context menu: "Play with…", "Download".
  On Android a long-press of OK does the same **(inferred** from `registerForContextMenu`).
- BACK:
  1. close the drawer, else
  2. if scrolled, smooth-scroll to the top and re-focus, else
  3. toast "Нажмите еще раз [BACK] чтобы выйти" with a **2 s** window to exit.
- Pagination: the next page (20 items) loads as you scroll; requests are cached for 10 min.

**ISee grid** (`ISeeActivity` lines 174–262) behaves the same way:

- LEFT at column 0 → back button.
- UP in the first row → mode spinner or back button.
- DOWN from the toolbar → the last selected grid item.
- OK on the back button exits.

**Details:**

- Initial focus is **Watch**.
- The action row is a horizontal focus chain with LEFT and RIGHT blocked at the ends.
- DOWN goes to the description card, About, extras, then the Cast and Similar rows. Horizontal
  rows (`Widget.Tv.Row`, LinearLayoutManager) scroll with focus.
- Scrolling fades the backdrop.
- The last cast item swallows RIGHT (`R4/c` returns true for 22).

**Episodes:**

- Season chips: LEFT on the first chip wraps to the last and vice versa (`Q4/...0117p` default
  case). DOWN goes to the list.
- List: wraps top and bottom (non-compact), or uses LEFT/RIGHT to change season (compact).
  Selection change updates the preview.

**Search:** the SEARCH key (84) starts voice input on Android; on webOS use the on-screen keyboard.

**Player:** see the table in 3.7.

- Controls auto-hide after 3 s; BACK hides them first.
- The Skip/Next button grabs focus when it appears and the controls are hidden.

**Not in the app:** no handlers for CHANNEL_UP/DOWN, number keys, or colour keys were found in app
code (searched keycodes 7–16, 166, 167, 183–186 in `watch/`, `p5/`, `a5/`, `Q4/`). The screensaver
maps LEFT/PREV and RIGHT/NEXT to the previous or next clip and any other key to exit
(`Q4/...0117p` case 3).

**Touch-only or phone-only (skip on webOS):**

- swipe brightness and volume (`app_video_*_box`, `swipe_off`)
- double-tap seek (`tap_seek_*`)
- `max_brightness`
- the phone details layout (collapsing toolbar, chips)
- `item_episode_mobile`
- pull-to-refresh (SwipeRefreshLayout)
- the downloads and storage screens
- screen-orientation logic
- Android-TV-only features: home channels, Watch Next, DreamService screensaver, AFR, Firebase push,
  in-app APK updates, `WRITE_SETTINGS` screen-off delay

---

## 7. Gaps vs our spike (`/home/dmitry/Code/Personal/kinowatcher`)

1. **Refresh endpoint and shape.** The APK refreshes with `POST oauth2/device?grant_type=refresh_token&client_id&client_secret&refresh_token`,
   all in the query with an empty body. The spike posts a form to `oauth2/token`. Switch to the APK
   form, or try it first. Query-only POSTs are also CORS-simple.
2. **device_token poll extras.** The APK adds `username` and `timestamp` (ms). It polls every
   `interval + 3` s and honours `Retry-After` on 429. The spike uses `interval` with a fixed 3 s
   429 wait.
3. **Code hygiene.** Re-request the device code if `user_code` contains `0` or `O`. Show a QR code
   for `verification_uri?code=<user_code>` (200 dp ≈ 400 px).
4. **Token transport.** The APK uses only `Authorization: Bearer`. The spike's query-param mode is a
   web-only workaround; keep the probe, but note that the official client never uses
   `?access_token=`.
5. **Refresh policy.** The APK refreshes on demand at the first 401, with a 4 s dedup, and logs out
   if the refresh fails. It stores expiry = `expires_in − 60 s`. The spike is similar; add the
   dedup window and the "refresh failed → back to activation" path (it already logs out on
   `AuthExpired`).
6. **Client identity.** The APK uses `client_id=android` (secret in `OathInterface.java`). The spike
   uses the Kodi client. Each client shows up differently in the user's device list.
   `device/notify` from the APK uses `title="Android kino.watch"` and `software="Android<ver>"`.
7. **Mirrors and failover are missing in the spike.**
   - Add a host list (api.srvkp.com plus known mirrors; the APK's list is encrypted, so collect hosts
     from the Kodi add-on or the website).
   - Use 5 s per-host timeouts and fail over on network errors, 5xx, and non-JSON 403.
   - Persist `last_good_host`.
8. **CDN location.** The spike rewrites the query string to `?loc=ru|nl`. **The APK never touches the
   URL**, and replacing the query may break signed parameters (risk, **inferred**).
   - Use the URL as returned.
   - Expose a "Server" setting that reads `GET v1/device/info` and writes
     `POST v1/device/{id}/settings`. Send the current values for all fields, `streamingType=4`, and
     the chosen `serverLocation` id.
   - Optionally add the cdntogo speed test (`speed.<loc>-static-0N.cdntogo.net/speedtest/garbage.php?ckSize=100`).
9. **Stream choice.**
   - Default to `best` (highest `quality_id`), not 1080p.
   - For hls4 fall back to `url.hls` when `hls4` is missing.
   - Support the `ac3default=1` toggle.
   - Offer only `hls4`, `hls2` and `hls` (plus `http`) as in the APK.
10. **marktime policy differs.**
    - The APK sends on pause, play-ready, stop, error and exit, skipping when within 5 s of the last
      send. It has no 180 s or 90 % thresholds and no periodic timer.
    - It treats ≤ 1 s before the HLS end (or ≤ 15 s locally) as finished.
    - It marks the **previous episode watched when the playlist advances** (`toggle … status=1`).
    - The spike's 60 s timer is still sensible for a TV that gets powered off. Align the other rules
      and add the 5 s dedup.
11. **Resume reconciliation.** Keep a local `playback_positions` store (localStorage) with
    `_pos/_dur/_finished/_sent`. Prefer local if newer. Start from 0 if the server says
    `status == 1`. Drop the saved position at < 5 s or within 15 s of the end.
12. **Playlist and autoplay.**
    - Build the whole season list into a playlist and auto-advance (pref `next_episode`, default
      on). If it's off, pause at the start of the next item with a toast.
    - Add a Random-episode button that shuffles the rest.
    - The default start is the first episode with `watching.status != 1`. The spike's
      `toPlayable` does this already.
13. **Intro and outro skip (new).**
    - `GET {api}/api2/introdb/segments?imdb_id=tt%07d&season&episode`.
    - Auto-seek past `intro` (pref on), and show "Пропустить заставку" / "Следующая серия" buttons
      that take focus.
    - Cache 7 d, 404 for 1 d.
14. **Track memory.**
    - Remember audio by normalised name plus occurrence, and subtitles by label or `disabled`, **per
      item id**.
    - Toast when the remembered track is missing.
    - Prefer FORCED/RUS subtitles by default.
    - The APK relies on **HLS4 manifest subtitles**, not `subtitles[].url`. The spike's SRT→VTT
      side-loading is an extra fallback for hls2/hls or when renditions are missing.
15. **Player UX to copy.**
    - LEFT/RIGHT = ±10 s while controls are hidden.
    - Seek bar ±60 s; hold-to-accelerate `min(6, repeat/4 + 1) × 10 s` with a 600 ms commit.
    - BACK hides the controls first.
    - Controls hide after 3 s (configurable 2–20 s or never).
    - Top bar with title and clock; audio, subtitle and quality pills; round 52 dp buttons;
      remaining-time toggle; speed 0.25–2×; subtitle delay and appearance; per-item zoom.
16. **Search.** Use `api2/v1.1/items/search?q=` (the APK's main search). Keep local search history.
    Add actor/director search via `v1/items?actor=` / `director=` with `sort=year-`.
17. **Catalog.**
    - Implement the type and section matrix (`fresh`, `popular`, `hot` shortcuts, `updated-`,
      `views-`, cartoons `genre=23`, `quality=4k`).
    - Add the client-side anime filter (genre 25).
    - Add the Filter screen params (`conditions[]`, `finished`, `country`, `subtitles`).
    - Paging is 20 per page; cache lists for 10 min.
18. **Other screens the spike lacks:**
    - Я смотрю (`watching/serials|movies?subscribed=1`)
    - История (`v1/history?perpage=10`, `history/clear-for-media`)
    - Закладки (folders CRUD)
    - Подборки
    - ТВ channels (`v1/tv`, play `stream`, sort by last watched)
    - like/dislike (`items/vote`), watchlist toggle, mark watched/unwatched for season or episode
    - comments, similar, backdrop (`api2/v1/backdrop/{imdb}`), cast photos from media.srvkp.com
    - user info and subscription-days warning (`v1/user`)
19. **Design system.** Port the tokens in 5.1, the focus treatments in 5.4 (white ring + 1.08 scale
    on posters; accent fill on buttons, chips and rows; 180 ms ease-in-out; optional 5 s rainbow
    glow) and the three accent palettes. Use 2 CSS px per dp on a 1920×1080 viewport.
20. **Not portable / skip:** AAC→AC3 FFmpeg re-encoding, AFR, screensaver, downloads, Firebase
    push, Android TV channels, touch gestures, NTP clock-skew TLS fallback, and the APK-signature
    checks.