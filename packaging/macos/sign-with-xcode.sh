#!/usr/bin/env bash
# Signs a finished Beam-macOS.dmg and has Apple check it, with the developer account that is
# signed in to Xcode on this Mac. No certificate file, key or password is needed.
#   packaging/macos/sign-with-xcode.sh TEAM_ID Beam-macOS.dmg     writes dist/Beam-macOS.dmg
set -euo pipefail
TEAM="$1"
SOURCE="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
WORK="$(mktemp -d)"
MOUNT="$WORK/disk"
trap 'hdiutil detach -quiet "$MOUNT" 2>/dev/null || true; rm -rf "$WORK"' EXIT

ARCHIVE="$WORK/Beam.xcarchive"
mkdir -p "$ARCHIVE/Products/Applications" "$MOUNT" dist
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$MOUNT" "$SOURCE"
ditto "$MOUNT/Beam.app" "$ARCHIVE/Products/Applications/Beam.app"
hdiutil detach -quiet "$MOUNT"
APP="$ARCHIVE/Products/Applications/Beam.app"
xattr -cr "$APP"
read_plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$APP/Contents/Info.plist"; }

cat > "$ARCHIVE/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>ApplicationProperties</key><dict>
    <key>ApplicationPath</key><string>Applications/Beam.app</string>
    <key>Architectures</key><array><string>arm64</string><string>x86_64</string></array>
    <key>CFBundleIdentifier</key><string>$(read_plist CFBundleIdentifier)</string>
    <key>CFBundleShortVersionString</key><string>$(read_plist CFBundleShortVersionString)</string>
    <key>CFBundleVersion</key><string>$(read_plist CFBundleVersion)</string>
    <key>SigningIdentity</key><string>-</string>
    <key>Team</key><string>$TEAM</string>
  </dict>
  <key>ArchiveVersion</key><integer>2</integer>
  <key>CreationDate</key><date>$(date -u +%Y-%m-%dT%H:%M:%SZ)</date>
  <key>Name</key><string>Beam</string>
  <key>SchemeName</key><string>Beam</string>
</dict></plist>
EOF
cat > "$WORK/options.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>developer-id</string>
  <key>destination</key><string>upload</string>
  <key>signingStyle</key><string>automatic</string>
  <key>teamID</key><string>$TEAM</string>
</dict></plist>
EOF

xcodebuild -exportArchive -archivePath "$ARCHIVE" -exportOptionsPlist "$WORK/options.plist" \
  -exportPath "$WORK/upload" -allowProvisioningUpdates
echo "Sent to Apple. Waiting for the answer, usually a few minutes."
for _ in $(seq 60); do
  if xcodebuild -exportNotarizedApp -archivePath "$ARCHIVE" -exportPath "$WORK/ready" > "$WORK/log" 2>&1; then break; fi
  sleep 30
done
READY="$WORK/ready/Beam.app"
[[ -d "$READY" ]] || { cat "$WORK/log"; exit 1; }

codesign --verify --strict --deep "$READY"
for part in "$READY" "$READY/Contents/MacOS/beam-engine"; do
  codesign -dvv "$part" 2>&1 | grep -q "TeamIdentifier=$TEAM" || { echo "error: $part is not signed by $TEAM"; exit 1; }
done
xcrun stapler validate "$READY"
spctl --assess --type execute -v "$READY"

python3 -m venv "$WORK/python"
"$WORK/python/bin/pip" install -q dmgbuild==1.6.7
rm -f dist/Beam-macOS.dmg
"$WORK/python/bin/dmgbuild" -s packaging/macos/dmg/settings.py -D app="$READY" \
  -D picture="packaging/macos/dmg/signed.png" Beam dist/Beam-macOS.dmg
shasum -a 256 dist/Beam-macOS.dmg
