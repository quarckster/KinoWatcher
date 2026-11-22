// Tiny DOM builder: h("div.cls", {attrs}, children...)
// Chromium 53: no Element.append/prepend/replaceWith, so only appendChild.

type Child = Node | string | null | undefined | false;

export function h(
  tag: string,
  attrs?: { [k: string]: any } | null,
  ...children: (Child | Child[])[]
): HTMLElement {
  const parts = tag.split(".");
  const el = document.createElement(parts[0] || "div");
  if (parts.length > 1) el.className = parts.slice(1).join(" ");
  if (attrs) {
    Object.keys(attrs).forEach((k) => {
      const v = attrs[k];
      if (v === undefined || v === null || v === false) return;
      if (k.indexOf("on") === 0 && typeof v === "function") el.addEventListener(k.slice(2), v);
      else if (k === "text") el.textContent = v;
      else if (k === "class") el.className += " " + v;
      else if (k === "style" && typeof v === "object") Object.keys(v).forEach((s) => ((el.style as any)[s] = v[s]));
      else el.setAttribute(k, v === true ? "" : String(v));
    });
  }
  appendChildren(el, children);
  return el;
}

export function appendChildren(el: HTMLElement, children: (Child | Child[])[]): void {
  const append = (c: Child | Child[]) => {
    if (c === null || c === undefined || c === false) return;
    if (Array.isArray(c)) c.forEach(append);
    else el.appendChild(typeof c === "string" ? document.createTextNode(c) : c);
  };
  children.forEach(append);
}

export function clear(el: HTMLElement): void {
  while (el.firstChild) el.removeChild(el.firstChild);
}

export function remove(el: Element | null): void {
  if (el && el.parentNode) el.parentNode.removeChild(el);
}

/** A remote-focusable button. */
export function btn(label: string | Node, onClick: () => void, extraClass = ""): HTMLElement {
  const b = h("button.focusable.btn" + (extraClass ? "." + extraClass.split(" ").join(".") : ""), { onclick: onClick });
  appendChildren(b, [label]);
  return b;
}

export function fmtTime(sec: number): string {
  if (!isFinite(sec) || sec < 0) sec = 0;
  const s = Math.floor(sec % 60);
  const m = Math.floor((sec / 60) % 60);
  const hr = Math.floor(sec / 3600);
  return (hr ? hr + ":" + two(m) : String(m)) + ":" + two(s);
}

/** 3900 → "1 ч 05 мин", 1500 → "25 мин". */
export function fmtDuration(sec: number): string {
  sec = Math.round(sec || 0);
  const hr = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (hr) return hr + " ч " + two(m) + " мин";
  return m + " мин";
}

export function two(n: number): string {
  return n < 10 ? "0" + n : String(n);
}

/** Russian plural: plural(3, "сезон", "сезона", "сезонов"). */
export function plural(n: number, one: string, few: string, many: string): string {
  const m10 = n % 10;
  const m100 = n % 100;
  if (m10 === 1 && m100 !== 11) return one;
  if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return few;
  return many;
}
