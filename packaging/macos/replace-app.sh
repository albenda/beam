#!/usr/bin/env bash
# Puts a signed Beam.app into a finished Beam-macOS.dmg and keeps its window. Only the Mac's own tools.
#   packaging/macos/replace-app.sh SOURCE.dmg Beam.app OUT.dmg
set -euo pipefail
SOURCE="$1"; APP="$2"; OUT="$3"
PICTURES="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/dmg"
TMP="$(mktemp -d)"; DISK="$TMP/disk"; mkdir "$DISK"
trap 'hdiutil detach -quiet "$DISK" 2>/dev/null || true; rm -rf "$TMP"' EXIT
hdiutil convert -quiet "$SOURCE" -format UDRW -o "$TMP/open.dmg"
hdiutil resize -size 100m "$TMP/open.dmg"
hdiutil attach -quiet -nobrowse -mountpoint "$DISK" "$TMP/open.dmg"
rm -rf "$DISK/Beam.app"
ditto "$APP" "$DISK/Beam.app"
tiffutil -cathidpicheck "$PICTURES/signed.png" "$PICTURES/signed@2x.png" -out "$TMP/picture.tiff"
# The window finds its picture by this file, so its content is replaced, not the file.
cat "$TMP/picture.tiff" > "$DISK/.background.tiff"
rm -rf "$DISK/.fseventsd" "$DISK/.Trashes"
codesign --verify --strict --deep "$DISK/Beam.app"
hdiutil detach -quiet "$DISK"
hdiutil resize -sectors min "$TMP/open.dmg"
rm -f "$OUT"
hdiutil convert -quiet "$TMP/open.dmg" -format UDZO -imagekey zlib-level=9 -o "$OUT"
