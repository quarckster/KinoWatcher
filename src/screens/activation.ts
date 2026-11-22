// Device activation: big code + QR code (Android app ActivateActivity).

import qrcode from "qrcode-generator";
import { btn, h, two } from "../dom";
import { log } from "../log";
import { AuthExpired, getDeviceCode, pollDeviceToken } from "../api/auth";
import { reset, type Screen } from "../ui/router";

function qrSvg(text: string): HTMLElement {
  const qr = qrcode(0, "M");
  qr.addData(text);
  qr.make();
  const box = h("div.qr");
  box.innerHTML = qr.createSvgTag({ cellSize: 10, margin: 2, scalable: true });
  return box;
}

export function showActivation(onDone: () => void): void {
  let cancelled = false;
  let countdown = 0;
  const uri = h("div.verify-uri", { text: "…" });
  const code = h("div.user-code", { text: "· · · · ·" });
  const qrBox = h("div.qr-box");
  const timer = h("div.status", { text: "Запрашиваем код активации…" });
  const again = btn("Получить новый код", () => {
    cancelled = true;
    showActivation(onDone);
  }, "pill");

  const el = h(
    "div.screen.activation",
    null,
    h(
      "div.activation-box",
      null,
      h("div.logo.big", null, h("span.logo-kino", { text: "kino" }), h("span.logo-watch", { text: "watch" })),
      h(
        "div.activation-cols",
        null,
        h(
          "div.activation-text",
          null,
          h("p", { text: "Откройте на телефоне или компьютере" }),
          uri,
          h("p", { text: "и введите код" }),
          code,
          timer,
          again,
        ),
        h("div.activation-qr", null, qrBox, h("p.hint", { text: "или отсканируйте QR-код" })),
      ),
    ),
  );

  const screen: Screen = {
    el,
    menu: false,
    dispose: () => {
      cancelled = true;
      clearInterval(countdown);
    },
  };
  reset(screen);

  (async () => {
    try {
      const dc = await getDeviceCode((msg) => !cancelled && (timer.textContent = msg));
      if (cancelled) return;
      code.textContent = dc.userCode;
      uri.textContent = dc.verificationUri.replace(/^https?:\/\//, "");
      qrBox.appendChild(qrSvg(dc.verificationUri + "?code=" + encodeURIComponent(dc.userCode)));
      const until = Date.now() + dc.expiresIn * 1000;
      const tick = () => {
        const left = Math.max(0, Math.round((until - Date.now()) / 1000));
        timer.textContent = "Код действует ещё " + Math.floor(left / 60) + ":" + two(left % 60);
      };
      tick();
      countdown = window.setInterval(tick, 1000);
      log("Device code " + dc.userCode + ", polling every " + dc.interval + "s");
      const ok = await pollDeviceToken(dc, () => cancelled);
      if (ok && !cancelled) {
        cancelled = true;
        clearInterval(countdown);
        onDone();
      }
    } catch (e) {
      if (cancelled) return;
      clearInterval(countdown);
      if (e instanceof AuthExpired) {
        log("Activation code expired, requesting a new one", "warn");
        showActivation(onDone);
      } else {
        timer.textContent = "Ошибка активации: " + e;
        log("Activation failed: " + e, "err");
      }
    }
  })();
}
