#!/usr/bin/env bash
# Builds dist/Beam-macOS.dmg. Run on a Mac with Rust and Xcode's command line tools.
#   packaging/macos/build-app.sh            both Apple silicon and Intel
#   packaging/macos/build-app.sh native     only this Mac's processor, faster
#
# To open without a warning on other Macs it has to be signed and notarized by Apple:
#   SIGN_IDENTITY   the name of the "Developer ID Application" certificate in the keychain
#   NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER   an App Store Connect API key: file, id and issuer
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' engine/Cargo.toml | head -1)"
case "$(uname -m)" in arm64) NATIVE=aarch64 ;; *) NATIVE=x86_64 ;; esac
if [[ "${1:-}" == native ]]; then CPUS=("$NATIVE"); else CPUS=(aarch64 x86_64); fi
export MACOSX_DEPLOYMENT_TARGET=12.0

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/Beam.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" dist

ENGINES=() SHELLS=()
for cpu in "${CPUS[@]}"; do
  rustup target add "$cpu-apple-darwin" >/dev/null
  cargo build --release -p beam-engine --target "$cpu-apple-darwin"
  ENGINES+=("target/$cpu-apple-darwin/release/beam-engine")
  swift_cpu="${cpu/aarch64/arm64}"
  swiftc -O -swift-version 5 -target "$swift_cpu-apple-macos12.0" \
    packaging/macos/main.swift -o "$WORK/Beam-$cpu"
  SHELLS+=("$WORK/Beam-$cpu")
done
lipo -create "${ENGINES[@]}" -output "$APP/Contents/MacOS/beam-engine"
lipo -create "${SHELLS[@]}" -output "$APP/Contents/MacOS/Beam"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
cp LICENSE THIRD_PARTY_NOTICES.md "$APP/Contents/Resources/"

ICONS="$WORK/Beam.iconset"
mkdir "$ICONS"
for size in 16 32 128 256 512; do
  sips -z $size $size assets/beam-512.png --out "$ICONS/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  if ((double <= 512)); then
    sips -z $double $double assets/beam-512.png --out "$ICONS/icon_${size}x${size}@2x.png" >/dev/null
  fi
done
iconutil -c icns "$ICONS" -o "$APP/Contents/Resources/Beam.icns"

# Without a certificate the signature only lets the app run on Apple silicon. The hardened
# runtime is what Apple asks for, and it is on in both cases so that the tests see it too.
IDENTITY="${SIGN_IDENTITY:--}"
SIGN=(codesign --force --options runtime --sign "$IDENTITY")
[[ "$IDENTITY" == - ]] || SIGN+=(--timestamp)
"${SIGN[@]}" --identifier io.beam.engine "$APP/Contents/MacOS/beam-engine"
"${SIGN[@]}" "$APP"
codesign --verify --strict --deep "$APP"

notarize() {
  xcrun notarytool submit "$1" --wait --timeout 30m \
    --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" | tee "$WORK/notary.log"
  grep -q "status: Accepted" "$WORK/notary.log"
}
PICTURE=unsigned
if [[ "$IDENTITY" != - ]]; then
  PICTURE=signed
  ditto -c -k --keepParent "$APP" "$WORK/Beam.zip"
  notarize "$WORK/Beam.zip"
  xcrun stapler staple "$APP"
fi

rm -rf dist/Beam.app dist/Beam-macOS.dmg
cp -R "$APP" dist/Beam.app
python3 -m venv "$WORK/python"
"$WORK/python/bin/pip" install -q dmgbuild==1.6.7
"$WORK/python/bin/dmgbuild" -s packaging/macos/dmg/settings.py -D app="$APP" \
  -D picture="packaging/macos/dmg/$PICTURE.png" Beam dist/Beam-macOS.dmg
if [[ "$IDENTITY" != - ]]; then
  codesign --force --timestamp --sign "$IDENTITY" dist/Beam-macOS.dmg
  notarize dist/Beam-macOS.dmg
  xcrun stapler staple dist/Beam-macOS.dmg
fi
echo "Built dist/Beam-macOS.dmg ($VERSION, ${CPUS[*]}, $PICTURE)"
