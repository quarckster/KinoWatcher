// Load images just ahead of where focus is, like YouTube TV preloads only
// what's about to be shown. Home has ~170 posters; fetching and decoding all
// of them at start competed with rendering the rows on the TV's weak CPU.
// (IntersectionObserver doesn't help here: the overflow:hidden row
// viewports clip intersections, so posters would only load once already on
// screen and pop in late.)

/** Remember `src` for later instead of loading it now. */
export function deferSrc(img: HTMLImageElement, src: string): void {
  if (src) img.setAttribute("data-src", src);
}

function load(img: Element): void {
  const src = img.getAttribute("data-src");
  if (!src) return;
  img.removeAttribute("data-src");
  (img as HTMLImageElement).src = src;
}

/** Load every deferred image inside `root`. */
export function loadImages(root: Element): void {
  const imgs = root.querySelectorAll("img[data-src]");
  for (let i = 0; i < imgs.length; i++) load(imgs[i]);
}

/** Load the deferred images of children [from, from + count) of a row track. */
export function primeRow(track: Element, from: number, count: number): void {
  const kids = track.children;
  const end = Math.min(kids.length, from + count);
  for (let i = Math.max(0, from); i < end; i++) {
    const img = kids[i].querySelector("img[data-src]");
    if (img) load(img);
  }
}

/** Called when `el` gets focus: load what's coming next in its row. */
export function primeAround(el: HTMLElement): void {
  const track = el.parentElement;
  if (!track || track.getAttribute("data-scroll") !== "h") return;
  primeRow(track, Array.prototype.indexOf.call(track.children, el) - 2, 11);
}
