// KinoWatcher: kino.watch client for LG webOS TVs.
// Startup: tokens → (refresh) → device/notify → home. See docs/reference/.

import "@fontsource/roboto/cyrillic-400.css";
import "@fontsource/roboto/cyrillic-500.css";
import "@fontsource/roboto/cyrillic-700.css";
import "@fontsource/roboto/latin-400.css";
import "@fontsource/roboto/latin-500.css";
import "@fontsource/roboto/latin-700.css";
import "./styles/theme.css";
import "./styles/screens.css";
import "./styles/player.css";

import { log } from "./log";
import { AuthExpired, clearTokens, hasTokens, isTokenExpired, refreshToken } from "./api/auth";
import { api, clearCache, notifyDevice, setAuthExpiredHandler } from "./api/client";
import { logCapabilities } from "./player/player";
import { clearUser, loadUser } from "./api/user";
import { initRouter, push, reset } from "./ui/router";
import { toast } from "./ui/toast";
import { initMenu, type MenuActions } from "./screens/menu";
import { showActivation } from "./screens/activation";
import { homeScreen } from "./screens/home";
import { sectionScreen } from "./screens/section";
import { installMock } from "./dev/mock";

let currentId = "home";

const menu: MenuActions = {
  currentId: () => currentId,
  home: () => {
    currentId = "home";
    reset(homeScreen(menu));
  },
  section: (id) => {
    // Sections sit on top of Home, so Back returns there.
    currentId = id;
    reset(homeScreen(menu));
    push(sectionScreen(id));
  },
  logout: () => {
    api.post("device/unlink").catch((e) => log("device/unlink: " + e, "warn"));
    clearTokens();
    clearCache();
    clearUser();
    showActivation(afterLogin);
  },
};

function showHome(): void {
  currentId = "home";
  reset(homeScreen(menu));
}

async function afterLogin(): Promise<void> {
  notifyDevice();
  showHome();
  loadUser().then((u) => {
    if (!u) return;
    if (!u.subscriptionActive) toast("Подписка kino.watch не активна", "error", 6000);
    else if (u.days <= 3) toast("Подписка закончится через " + u.days + " дн.", "info", 6000);
  });
}

async function start(): Promise<void> {
  initRouter();
  initMenu(menu);
  setAuthExpiredHandler(() => {
    toast("Сеанс истёк, активируйте телевизор снова", "error");
    showActivation(afterLogin);
  });
  logCapabilities();
  if (!hasTokens()) return showActivation(afterLogin);
  if (isTokenExpired()) {
    try {
      await refreshToken();
    } catch (e) {
      if (e instanceof AuthExpired) return showActivation(afterLogin);
      log("Token refresh failed: " + e, "err"); // offline? try anyway
    }
  }
  await afterLogin();
}

// Dev only: /?mock runs against a fake API (src/dev/mock.ts).
if (import.meta.env.DEV && /[?&]mock\b/.test(location.search)) installMock();

start();
