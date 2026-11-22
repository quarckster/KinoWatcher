// Short on-screen messages (bottom-left), like Android toasts.

import { h, remove } from "../dom";

let current: HTMLElement | null = null;
let timer = 0;

export function toast(message: string, kind: "info" | "error" = "info", ms = 3000): void {
  remove(current);
  clearTimeout(timer);
  current = h("div.toast.toast-" + kind, { text: message });
  document.body.appendChild(current);
  const el = current;
  timer = window.setTimeout(() => {
    el.classList.add("hiding");
    window.setTimeout(() => remove(el), 300);
  }, ms);
}
