#!/usr/bin/env bash
# Opens the disk image as a person sees it, in light and in dark, and copies Beam to Applications.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
mkdir -p dist/screens
hdiutil attach -quiet dist/Beam-macOS.dmg
[[ "$(readlink /Volumes/Beam/Applications)" == /Applications ]]
for look in false true; do
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $look" || true
  open /Volumes/Beam
  sleep 5
  screencapture -x "dist/screens/install-dark-$look.png" || true
done
osascript -e 'tell application "System Events" to tell appearance preferences to set dark mode to false' || true
rm -rf /Applications/Beam.app
ditto /Volumes/Beam/Beam.app /Applications/Beam.app
hdiutil detach -quiet /Volumes/Beam
codesign --verify --strict --deep /Applications/Beam.app
# Signed by Apple, or stopped once on other Macs.
if ! spctl --assess --type execute -vv /Applications/Beam.app; then
  if [[ -n "${SIGN_IDENTITY:-}" ]]; then exit 1; fi
fi
