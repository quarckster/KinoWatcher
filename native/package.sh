#!/bin/sh
# Build a native crate and wrap it in a native-app IPK:
#   ./package.sh ndl-probe  ->  target/<app id>_<version>_arm.ipk
# The crate's webos/appinfo.json gives the app id, version and binary name.
# Install it like the web app (luna appInstallService/dev/install).
set -eu
cd "$(dirname "$0")"
CRATE=${1:?usage: package.sh <crate>}

cargo build --release -p "$CRATE"

ID=$(sed -n 's/.*"id": *"\([^"]*\)".*/\1/p' "$CRATE/webos/appinfo.json")
VERSION=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$CRATE/webos/appinfo.json")
BIN=$(sed -n 's/.*"main": *"\([^"]*\)".*/\1/p' "$CRATE/webos/appinfo.json")
WORK=target/ipk-$ID
OUT=target/${ID}_${VERSION}_arm.ipk

rm -rf "$WORK"
APP="$WORK/data/usr/palm/applications/$ID"
PKG="$WORK/data/usr/palm/packages/$ID"
mkdir -p "$APP" "$PKG" "$WORK/control"
cp "$CRATE/webos/appinfo.json" "$CRATE/webos/icon.png" "$APP/"
cp "target/armv7-unknown-linux-gnueabi/release/$BIN" "$APP/"
chmod 755 "$APP/$BIN"
SERVICES=""
# An optional native Luna service: webos/services.json names its id and
# executable (a binary of the same crate).
if [ -f "$CRATE/webos/services.json" ]; then
    SID=$(sed -n 's/.*"id": *"\([^"]*\)".*/\1/p' "$CRATE/webos/services.json")
    SBIN=$(sed -n 's/.*"executable": *"\([^"]*\)".*/\1/p' "$CRATE/webos/services.json")
    SVC="$WORK/data/usr/palm/services/$SID"
    mkdir -p "$SVC"
    cp "$CRATE/webos/services.json" "$SVC/"
    cp "target/armv7-unknown-linux-gnueabi/release/$SBIN" "$SVC/"
    chmod 755 "$SVC/$SBIN"
    printf '{\n  "name": "%s",\n  "version": "%s"\n}\n' "$SID" "$VERSION" > "$SVC/package.json"
    SERVICES=$(printf ',\n  "services": ["%s"]' "$SID")
fi
printf '{\n  "id": "%s",\n  "version": "%s",\n  "app": "%s"%s\n}\n' "$ID" "$VERSION" "$ID" "$SERVICES" > "$PKG/packageinfo.json"
SIZE=$(du -sb "$WORK/data" | cut -f1)

cat > "$WORK/control/control" <<EOF
Package: $ID
Version: $VERSION
Section: misc
Priority: optional
Architecture: all
Installed-Size: $SIZE
Maintainer: kinowatcher
Description: $CRATE
webOS-Package-Format-Version: 2
webOS-Packager-Version: x.y.x
EOF
echo "2.0" > "$WORK/debian-binary"

# Like ares-package: member names without a leading "./" (the TV's parser
# rejects them).
tar -C "$WORK/control" --owner=0 --group=0 -czf "$WORK/control.tar.gz" control
tar -C "$WORK/data" --owner=0 --group=0 -czf "$WORK/data.tar.gz" usr
# The ar container by hand: GNU ar writes "name/" member names, which the
# TV's installer rejects ("ipk parsing" failed); ares-package writes plain ones.
python3 - "$OUT" "$WORK/debian-binary" "$WORK/control.tar.gz" "$WORK/data.tar.gz" <<'PY'
import os, sys, time
out, members = sys.argv[1], sys.argv[2:]
with open(out, "wb") as f:
    f.write(b"!<arch>\n")
    for path in members:
        data = open(path, "rb").read()
        name = os.path.basename(path)
        hdr = "%-16s%-12d%-6d%-6d%-8s%-10d`\n" % (name, int(time.time()), 0, 0, "100644", len(data))
        f.write(hdr.encode())
        f.write(data)
        if len(data) % 2:
            f.write(b"\n")
PY
echo "$OUT"
