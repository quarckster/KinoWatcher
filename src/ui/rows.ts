// Settings-style rows (label and description on the left, value on the
// right), shared by Settings and Filter.

import { h } from "../dom";
import { t } from "../i18n";
import type { Choice } from "../settings";
import { pickOption } from "./components";

/** A settings row: label (+ description) on the left, value on the right. */
export function settingRow(label: string, sub: string, value: string, onClick: () => void, cls = ""): HTMLElement {
  const v = h("span.set-value", { text: value });
  const row = h(
    "button.focusable.set-row" + (cls ? "." + cls : ""),
    { onclick: onClick },
    h("span.set-text", null, h("span.set-label", { text: label }), sub ? h("span.set-sub", { text: sub }) : null),
    v,
  );
  (row as any)._value = v;
  return row;
}

export function setValue(row: HTMLElement, text: string): void {
  ((row as any)._value as HTMLElement).textContent = text;
}

export function toggleRow(label: string, sub: string, on: boolean, onFlip: (row: HTMLElement, on: boolean) => void): HTMLElement {
  let state = on;
  const row = settingRow(label, sub, "", () => {
    state = !state;
    paint();
    onFlip(row, state);
  }, "toggle");
  const paint = () => {
    row.classList.toggle("on", state);
    setValue(row, state ? t("on") : t("off"));
  };
  (row as any)._set = (v: boolean) => {
    state = v;
    paint();
  };
  paint();
  return row;
}

export function choiceRow<T extends string>(label: string, title: string, choices: Choice<T>[], current: () => T, onPick: (v: T) => void): HTMLElement {
  const labelOf = (v: T) => (choices.filter((c) => c.value === v)[0] || { label: v }).label;
  const row = settingRow(label, "", labelOf(current()), () => {
    const cur = current();
    pickOption(title, choices.map((c) => ({ label: c.label, sub: c.sub, value: c.value })), choices.map((c) => c.value).indexOf(cur), (v) => {
      onPick(v);
      setValue(row, labelOf(v));
    });
  });
  return row;
}
