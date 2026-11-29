// Dev-only fake API (`npm run dev`, then open /?mock): lets the UI run
// without an account. Never included in production builds (main.ts guards it
// with import.meta.env.DEV, so the bundler drops this module).

const TEST_STREAM = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
const COLORS = ["#2b5278", "#7a2b52", "#2b7a4b", "#7a5a2b", "#4b2b7a", "#2b6a7a", "#7a2b2b"];
const TITLES = ["Тёмные воды", "Северный ветер", "Последний рейс", "Город огней", "Тихая гавань", "Звёздная пыль", "Код доступа", "Белые ночи", "Чужие письма", "Дорога домой"];

function poster(id: number, w: number, hgt: number): string {
  const c = COLORS[id % COLORS.length];
  const t = TITLES[id % TITLES.length];
  const svg =
    '<svg xmlns="http://www.w3.org/2000/svg" width="' + w + '" height="' + hgt + '" viewBox="0 0 ' + w + ' ' + hgt + '" preserveAspectRatio="xMidYMid slice">' +
    '<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="' + c + '"/><stop offset="1" stop-color="#111"/></linearGradient></defs>' +
    '<rect width="100%" height="100%" fill="url(#g)"/>' +
    '<text x="50%" y="50%" fill="#fff" font-family="sans-serif" font-size="' + Math.round(w / 9) + '" text-anchor="middle">' + t + " #" + id + "</text></svg>";
  return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
}

function brief(id: number): any {
  const serial = id % 2 === 0;
  return {
    id,
    type: serial ? "serial" : "movie",
    title: TITLES[id % TITLES.length] + " " + id + " / Original Title " + id,
    year: 2000 + (id % 25),
    quality: id % 3 === 0 ? 2160 : 1080,
    posters: { small: poster(id, 165, 250), medium: poster(id, 250, 375), big: poster(id, 500, 750), wide: poster(id, 1280, 720) },
    new: serial && id % 4 === 0 ? 2 : 0,
    subtitles: id % 3 === 0 ? "0" : "2",
    ac3: id % 2,
    rating_percentage: 60 + (id % 35),
    kinopoisk_rating: 5 + (id % 40) / 10,
    imdb_rating: id % 5 === 0 ? 0 : 5.5 + (id % 35) / 10,
    total: serial ? 24 : undefined,
    watched: serial ? 5 : undefined,
  };
}

function video(id: number, n: number, watchedUpTo: number, title?: string): any {
  const status = n < watchedUpTo ? 1 : n === watchedUpTo ? 0 : -1;
  return {
    id: id * 1000 + n,
    number: n,
    title: title || "Эпизод под номером " + n,
    thumbnail: poster(id * 10 + n, 480, 270),
    duration: 634,
    watching: { status, time: status === 0 ? 300 : 0 },
    audios: [
      { lang: "rus", codec: "aac", type: { title: "Дубляж" }, author: { title: "Пифагор" } },
      { lang: "eng", codec: "ac3", type: { title: "Оригинал" } },
    ],
    subtitles: [{ lang: "rus", url: "about:blank" }, { lang: "eng", url: "about:blank" }],
    files: [
      { quality: "720p", quality_id: 2, url: { hls4: TEST_STREAM, hls: TEST_STREAM } },
      { quality: "1080p", quality_id: 3, url: { hls4: TEST_STREAM, hls: TEST_STREAM } },
    ],
  };
}

function detail(id: number): any {
  const b = brief(id);
  const item: any = Object.assign({}, b, {
    imdb: 1234567,
    imdb_rating: 7.8,
    kinopoisk_rating: 7.4,
    rating_percentage: 86,
    countries: [{ title: "США" }, { title: "Канада" }],
    genres: [{ title: "Драма" }, { title: "Триллер" }],
    plot: "Длинное описание сюжета, которое занимает несколько строк, чтобы проверить обрезку текста. ".repeat(5),
    ac3: 1,
    subtitles: "2",
    age_rating: "16+",
    finished: id % 4 === 0,
    in_watchlist: id % 4 === 0,
    trailer: { id: 1, url: TEST_STREAM },
    duration: { total: 6340, average: 634 },
    cast: "Киану Ривз, Лоренс Фишберн, Кэрри-Энн Мосс, Хьюго Уивинг, Джо Пантольяно",
    director: "Лана Вачовски, Лилли Вачовски",
  });
  if (b.type === "serial") {
    item.seasons = [1, 2, 3].map((s) => ({
      number: s,
      episodes: [1, 2, 3, 4, 5, 6, 7, 8].map((n) => video(id, n, s === 1 ? 99 : s === 2 ? 3 : 0)),
    }));
  } else {
    item.videos = [video(id, 1, 1, "")];
  }
  return item;
}

function list(start: number, n = 20): any[] {
  const out: any[] = [];
  for (let i = 0; i < n; i++) out.push(brief(start + i));
  return out;
}

// Like the real server measured from the TV: the first poll gets a 502 HTML
// page, the next one "authorization_pending", then the token.
let polls = 0;

/** Return [httpStatus, body] for responses that aren't a plain 200. */
function special(path: string, q: URLSearchParams): [number, any] | null {
  if (path === "oauth2/device" && q.get("grant_type") === "device_token") {
    polls++;
    if (polls === 1) return [502, "<html><body>502 Bad Gateway</body></html>"];
    if (polls === 2) return [400, { status: 400, error: "authorization_pending" }];
  }
  return null;
}

function q0(q: URLSearchParams): string {
  return q.get("q") || "";
}

function route(path: string, q: URLSearchParams): any {
  const ok = { status: 200 };
  if (path === "oauth2/device" || path === "oauth2/token") {
    return { access_token: "mock", refresh_token: "mock", expires_in: 3600, code: "c", user_code: "ABCDE", verification_uri: "https://kino.watch/device", interval: 5, expires_in_code: 300 };
  }
  if (path === "v1/user") return { status: 200, user: { username: "demo", subscription: { active: true, days: 43.6 }, profile: { name: "demo", avatar: poster(7, 200, 200) } } };
  if (path === "v1/device/info") {
    const list = (label: string, opts: [number, string, string][], sel: number) => ({
      type: "list",
      label,
      value: opts.map(([id, l, d]) => ({ id, label: l, description: d, selected: id === sel })),
    });
    return {
      status: 200,
      device: {
        id: 4242,
        title: "LG 43UM7100PLB (KinoWatcher)",
        settings: {
          supportSsl: { label: "SSL", value: 1 },
          supportHevc: { label: "HEVC", value: 0 },
          supportHdr: { label: "HDR", value: 0 },
          support4k: { label: "4K", value: 0 },
          mixedPlaylist: { label: "Mixed playlist", value: 1 },
          streamingType: list("Тип потока", [[1, "HTTP", ""], [2, "HLS", ""], [3, "HLS2", ""], [4, "HLS4", ""]], 4),
          serverLocation: list("Сервер", [[1, "Нидерланды", "Амстердам"], [2, "Россия", "Москва"]], 1),
        },
      },
    };
  }
  if (path === "v1/items/search") {
    const term = q0(q).toLowerCase();
    return { status: 200, items: list(1, 60).filter((i) => i.title.toLowerCase().indexOf(term) !== -1).slice(0, 48) };
  }
  if (path === "v1/history") {
    const ids = [2, 3, 6, 9, 12, 15, 18, 21, 24, 27, 30];
    return {
      status: 200,
      history: ids.map((id, i) => ({
        time: 300,
        last_seen: Math.floor(Date.now() / 1000) - i * 86400,
        item: brief(id),
        media: { id: id * 1000 + 3, number: 3, snumber: id % 2 === 0 ? 2 : 0, duration: 634, thumbnail: poster(id * 10 + 3, 480, 270) },
      })),
      pagination: { total: 1, current: 1 },
    };
  }
  if (path === "v1/watching/movies") return { status: 200, items: list(71, 6).filter((i) => i.type === "movie") };
  if (path === "v1/genres") {
    return { status: 200, items: ["Драма", "Комедия", "Триллер", "Боевик", "Фантастика", "Ужасы", "Мелодрама", "Детектив"].map((title, i) => ({ id: i + 1, title })) };
  }
  if (path === "v1/countries") return { status: 200, items: ["США", "Россия", "Великобритания", "Франция", "Япония", "Корея"].map((title, i) => ({ id: i + 1, title })) };
  if (path === "v1/collections") {
    const page = Number(q.get("page")) || 1;
    return {
      status: 200,
      items: [0, 1, 2, 3, 4, 5, 6, 7].map((i) => ({ id: page * 10 + i, title: "Подборка " + (page * 10 + i), posters: { medium: poster(500 + page * 10 + i, 480, 270) } })),
      pagination: { total: 2, current: page },
    };
  }
  if (path === "v1/collections/view") return { status: 200, items: list(400, 10) };
  if (path === "v1/tv") {
    return {
      status: 200,
      channels: ["Спорт 1", "Спорт 2", "Евро 2028", "Кино ТВ"].map((title, i) => ({ id: i + 1, title, logos: { s: poster(900 + i, 200, 120), m: poster(900 + i, 400, 240) }, stream: TEST_STREAM })),
    };
  }
  if (path === "v1/bookmarks") {
    return { status: 200, items: [{ id: 1, title: "Посмотреть позже", count: 12 }, { id: 2, title: "Для детей", count: 3 }, { id: 3, title: "Любимое", count: 25 }] };
  }
  if (/^v1\/bookmarks\/\d+$/.test(path)) return { status: 200, items: list(300 + Number(path.split("/")[2]) * 10, 12), pagination: { total: 1, current: 1 } };
  if (path === "v1/bookmarks/get-item-folders") return { status: 200, folders: [{ id: 2, title: "Для детей" }] };
  if (path === "v1/bookmarks/create") return { status: 200, folder: { id: 9, title: "Новая", count: 0 } };
  if (path === "v1/watching/serials") return { status: 200, items: list(40, 6).filter((i) => i.type === "serial") };
  if (path === "v1/items/similar") return { status: 200, items: list(60, 12) };
  if (path === "api2/introdb/segments") return { intro: { start_ms: 4000, end_ms: 15000 }, outro: { start_ms: 600000, end_ms: 634000 } };
  if (path.indexOf("api2/v1/backdrop") === 0) return "";
  const m = /^v1\/items\/(\d+)$/.exec(path);
  if (m) return { status: 200, item: detail(Number(m[1])) };
  if (/^v1\/items(\/(fresh|popular|hot))?$/.test(path)) {
    const page = Number(q.get("page")) || 1;
    const seed = (path.length * 7 + (q.get("type") === "serial" ? 100 : 0) + page * 20) % 500;
    return { status: 200, items: list(seed + 1), pagination: { total: 3, current: page, perpage: 20 } };
  }
  if (path === "v1/watching/togglewatchlist") return { status: 200, watching: false };
  if (path === "v1/watching/toggle") return { status: 200, watched: 1 };
  if (path === "v1/items/vote") return { status: 200, voted: true, positive: 10, negative: 2 };
  return ok;
}

export function installMock(): void {
  // /?mock=login starts logged out, to show the activation screen.
  if (/mock=login/.test(location.search)) {
    ["kw.access_token", "kw.refresh_token", "kw.access_token_expire"].forEach((k) => localStorage.removeItem(k));
  } else try {
    localStorage.setItem("kw.access_token", "mock");
    localStorage.setItem("kw.refresh_token", "mock");
    localStorage.setItem("kw.access_token_expire", String(Math.floor(Date.now() / 1000) + 3600));
  } catch (e) {
    // ignore
  }
  const realFetch = window.fetch.bind(window);
  (window as any).fetch = (input: any, init?: any): Promise<Response> => {
    const url = String(input && input.url ? input.url : input);
    const u = new URL(url);
    if (!/srvkp|boramoraboom|service-kp/.test(u.hostname)) return realFetch(input, init);
    const path = u.pathname.replace(/^\//, "");
    const sp = special(path, u.searchParams);
    const status = sp ? sp[0] : 200;
    const body = sp ? sp[1] : route(path, u.searchParams);
    const text = typeof body === "string" ? body : JSON.stringify(body);
    // OAuth calls are slow on the real server (4–12 s); 3 s is enough to see it.
    const delay = path.indexOf("oauth2/") === 0 ? 3000 : 120;
    return new Promise((resolve) => setTimeout(() => resolve(new Response(text, { status })), delay));
  };
  console.log("[mock] fake kino.watch API installed");
}
