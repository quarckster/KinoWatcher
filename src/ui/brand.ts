// The kino.watch logo (from the site's logo.svg) and brand line
// "logo + kino.watch", as in the site's top bar.

import { h } from "../dom";

export const LOGO_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" width="48" height="48" aria-hidden="true">' +
  '<circle cx="24" cy="24" r="24" fill="rgba(255,255,255,0.2)"/>' +
  '<circle cx="24" cy="24" r="22" fill="#1c202b"/>' +
  '<path d="M11 16 17.5 32 24 20 30.5 32 37 16" fill="none" stroke="#ffffff" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>' +
  "</svg>";

export function logo(cls = "logo-mark"): HTMLElement {
  const el = h("span." + cls);
  el.innerHTML = LOGO_SVG;
  return el;
}

/** Logo + "kino.watch". `big` for the activation screen. */
export function brand(big = false): HTMLElement {
  return h("div.brand" + (big ? ".big" : ""), null, logo(), h("span.brand-name", { text: "kino.watch" }));
}
