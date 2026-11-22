// On-screen log: on the TV there is no console unless ares-inspect is attached,
// so every spike finding is also printed into #log.

const MAX_LINES = 14;

export function log(msg: string, level: "info" | "ok" | "warn" | "err" = "info"): void {
  const line = "[" + new Date().toTimeString().slice(0, 8) + "] " + msg;
  if (level === "err") console.error(line);
  else if (level === "warn") console.warn(line);
  else console.log(line);

  const el = document.getElementById("log");
  if (!el) return;
  const div = document.createElement("div");
  div.className = "log-" + level;
  div.textContent = line;
  el.appendChild(div);
  while (el.childNodes.length > MAX_LINES) el.removeChild(el.firstChild as Node);
}

export function toggleLog(): void {
  const el = document.getElementById("log");
  if (el) el.classList.toggle("hidden");
}
