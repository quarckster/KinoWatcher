// The app's version, from git (see docs/development.md, "Versions").
//
// A release is a tag vX.Y.Z; a build exactly there, without uncommitted
// changes, is X.Y.Z. Any other build is a pre-release of the next minor
// version, which sorts after the last release and before the next one:
// 0.3.0-dev.67+g0085fff (67 commits after v0.2.0, at 0085fff), with
// ".dirty" when tracked files have uncommitted changes. Outside a git
// checkout, package.json's version.
//
//   node scripts/version.mjs            the full version
//   node scripts/version.mjs --release  the last release (X.Y.Z: what
//                                       webOS's appinfo.json can carry)

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

function git(...args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
}

export function version() {
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8")).version;
  let tag;
  try {
    tag = git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*.[0-9]*.[0-9]*");
  } catch (e) {
    return { full: pkg, release: pkg, dev: false };
  }
  const release = tag.slice(1);
  const commits = Number(git("rev-list", "--count", tag + "..HEAD"));
  let dirty = false;
  try {
    git("diff", "--quiet", "HEAD");
  } catch (e) {
    dirty = true;
  }
  if (commits === 0 && !dirty) return { full: release, release, dev: false };
  const [major, minor] = release.split(".").map(Number);
  const hash = git("rev-parse", "--short", "HEAD");
  const full = major + "." + (minor + 1) + ".0-dev." + commits + "+g" + hash + (dirty ? ".dirty" : "");
  return { full, release, dev: true };
}

/** Set the version in a webOS appinfo.json. */
export function setAppinfoVersion(path, v) {
  const info = JSON.parse(readFileSync(path, "utf8"));
  info.version = v;
  writeFileSync(path, JSON.stringify(info, null, 2) + "\n");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const v = version();
  console.log(process.argv.includes("--release") ? v.release : v.full);
}
