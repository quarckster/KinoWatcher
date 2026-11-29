#!/bin/sh
# Build the IPK: the web app, plus the native player service
# (com.kinowatcher.app.player, native/player) when the webOS toolchain is in
# toolchain/ (see native/README.md). Without it the IPK has the web app only
# and the player uses hls.js or the built-in engine.
#
# Named by the full version and what it runs on: _arm with the service (a 32-bit ARM binary,
# tested on webOS 4.x; elsewhere the app falls back to hls.js), _all
# without. ares-package only checks the app's main file (index.html), so it
# always says _all.
set -eu
cd "$(dirname "$0")/.."
# The API client credentials come from .env.local (see .env.example).
if [ -z "${VITE_KINOWATCH_CLIENT_ID:-}" ] && ! grep -qs '^VITE_KINOWATCH_CLIENT_ID=.' .env.local .env.production.local; then
  echo "package: no API client credentials: copy .env.example to .env.local and fill it in" >&2
  exit 1
fi
npm run build
# The last release (X.Y.Z, for webOS) and the full version (a dev build's
# included): scripts/version.mjs.
VERSION=$(node scripts/version.mjs --release)
FULL=$(node scripts/version.mjs)
ID=com.kinowatcher.app.player
STAGE=build/service/$ID
rm -rf build/service
SERVICE_DIR=""
if [ -x toolchain/arm-webos-linux-gnueabi_sdk-buildroot/bin/arm-webos-linux-gnueabi-gcc ] && command -v cargo >/dev/null; then
  (cd native && KW_VERSION=$FULL cargo build --release -p player --bin player-service)
  mkdir -p "$STAGE"
  cp native/target/armv7-unknown-linux-gnueabi/release/player-service "$STAGE/"
  chmod 755 "$STAGE/player-service"
  cat > "$STAGE/services.json" <<JSON
{
  "id": "$ID",
  "description": "KinoWatcher native player",
  "engine": "native",
  "executable": "player-service",
  "services": [{ "name": "$ID" }]
}
JSON
  printf '{\n  "name": "%s",\n  "version": "%s"\n}\n' "$ID" "$VERSION" > "$STAGE/package.json"
  SERVICE_DIR=$STAGE
else
  echo "package: no webOS toolchain, packaging without the native player" >&2
fi
mkdir -p out
rm -f out/com.kinowatcher.app_*.ipk
npx ares-package --no-minify dist $SERVICE_DIR -o out
ARCH=all
[ -n "$SERVICE_DIR" ] && ARCH=arm
[ "${VERSION}_all" = "${FULL}_$ARCH" ] || mv "out/com.kinowatcher.app_${VERSION}_all.ipk" "out/com.kinowatcher.app_${FULL}_$ARCH.ipk"
ls out/com.kinowatcher.app_*.ipk
