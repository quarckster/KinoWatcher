// CDN speed test, as in the Android app's SpeedtestActivity: download from
// each location's speed-test host for a few seconds and report Mbit/s.
// Hosts from the Android app and the KP WebApp (docs/reference/api.md §6);
// `cors=true` asks the server for CORS headers (the WebApp's usage).

import { log } from "../log";

export interface SpeedLocation {
  id: "ams" | "msk";
  hosts: string[];
}

export const SPEED_LOCATIONS: SpeedLocation[] = [
  { id: "ams", hosts: ["speed.ams-static-14.cdntogo.net", "speed.ams-static-15.cdntogo.net", "speed.ams-static-01.cdntogo.net"] },
  { id: "msk", hosts: ["speed.msk-static-05.cdntogo.net", "speed.msk-static-06.cdntogo.net", "speed.msk-static-07.cdntogo.net"] },
];

const SECONDS = 5;

/**
 * Download from `host` for SECONDS and return Mbit/s (measured from the
 * first received bytes, so connection setup doesn't count). XHR rather
 * than fetch: Chromium 53 has no AbortController.
 */
function measure(host: string): Promise<number> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    let firstAt = 0;
    let firstBytes = 0;
    let loaded = 0;
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      xhr.abort();
      const secs = (Date.now() - firstAt) / 1000;
      if (!firstAt || secs <= 0.2) return reject(new Error("no data"));
      resolve(((loaded - firstBytes) * 8) / secs / 1e6);
    };
    const timer = window.setTimeout(finish, (SECONDS + 3) * 1000); // allow ~3 s to connect
    xhr.onprogress = (e) => {
      if (!firstAt) {
        firstAt = Date.now();
        firstBytes = e.loaded;
        window.setTimeout(finish, SECONDS * 1000);
      }
      loaded = e.loaded;
    };
    xhr.onload = finish;
    xhr.onerror = () => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      reject(new Error("network error"));
    };
    xhr.open("GET", "https://" + host + "/speedtest/garbage.php?cors=true&ckSize=100&r=" + Math.random());
    xhr.send();
  });
}

/** Test one location, trying its hosts in turn. */
export async function testLocation(loc: SpeedLocation): Promise<number> {
  let last: any = null;
  for (let i = 0; i < loc.hosts.length; i++) {
    try {
      const mbps = await measure(loc.hosts[i]);
      log("speedtest " + loc.hosts[i] + ": " + mbps.toFixed(1) + " Mbit/s", "ok");
      return mbps;
    } catch (e) {
      log("speedtest " + loc.hosts[i] + ": " + e, "warn");
      last = e;
    }
  }
  throw last;
}
