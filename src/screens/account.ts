// The site header's right side: subscription days pill + avatar. The avatar
// opens an account panel (the site's profile dropdown, TV-sized).

import { btn, clear, h } from "../dom";
import { currentUser, daysLabel, onUser, type UserInfo } from "../api/user";
import { confirmDialog } from "../ui/components";
import { icon } from "../ui/icons";
import { closeLayer, openLayer, type Layer } from "../ui/router";
import { t, tn } from "../i18n";

function avatarContent(u: UserInfo | null, cls: string): Node {
  if (u && u.avatar) {
    const img = h("img." + cls, { src: u.avatar, alt: "" });
    img.addEventListener("error", () => {
      const parent = img.parentNode;
      if (parent) parent.replaceChild(icon("person", "icon " + cls), img);
    });
    return img;
  }
  return icon("person", "icon " + cls);
}

/** Days pill + avatar button for the home top bar; call `dispose` when the screen goes. */
export function userBar(onLogout: () => void): { el: HTMLElement; dispose: () => void } {
  const days = h("span.days-pill.hidden");
  const avatar = btn(avatarContent(null, "avatar-img"), () => openAccount(onLogout), "avatar-btn");
  avatar.setAttribute("aria-label", t("profile"));
  const dispose = onUser((u) => {
    days.textContent = daysLabel(u);
    days.classList.remove("hidden");
    days.classList.toggle("warn", !u.subscriptionActive || u.days <= 3);
    clear(avatar);
    avatar.appendChild(avatarContent(u, "avatar-img"));
  });
  return { el: h("div.user-bar", null, days, avatar), dispose };
}

function openAccount(onLogout: () => void): void {
  const u = currentUser();
  let layer: Layer;
  const logout = btn(t("sign_out"), () => {
    closeLayer(layer);
    confirmDialog(t("unlink_confirm"), t("sign_out"), onLogout);
  }, "option");
  const el = h(
    "div.layer.panel-layer.right",
    null,
    h(
      "div.panel.account-panel",
      null,
      h(
        "div.account-head",
        null,
        h("span.account-avatar", null, avatarContent(u, "account-avatar-img")),
        h(
          "div.account-who",
          null,
          h("div.account-name", { text: u ? u.username : "…" }),
          h("div.account-sub" + (u && (!u.subscriptionActive || u.days <= 3) ? ".warn" : ""), {
            text: u ? (u.subscriptionActive ? t("sub_left", { days: tn("days_n", u.days) }) : t("sub_inactive")) : "",
          }),
        ),
      ),
      h("p.account-hint", { text: t("renew_hint") }),
      h("div.account-actions", null, logout),
    ),
  );
  layer = { el, initial: logout };
  openLayer(layer);
}
