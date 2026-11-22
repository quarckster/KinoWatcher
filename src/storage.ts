// localStorage persists across reboots on webOS.

const PREFIX = "kw.";

export function load(key: string): string | null {
  try {
    return localStorage.getItem(PREFIX + key);
  } catch (e) {
    return null;
  }
}

export function save(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(PREFIX + key);
    else localStorage.setItem(PREFIX + key, value);
  } catch (e) {
    // quota / private mode: nothing sensible to do on a TV
  }
}
