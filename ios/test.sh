#!/usr/bin/env bash
# Runs the iPhone app in the simulator against two real copies of Beam on this Mac.
#   ios/test.sh [en|he]     pictures of the screens end up in ios/build/shots
set -euo pipefail
cd "$(dirname "$0")"
LANGUAGE="${1:-en}"
DIR="$PWD/build/test-$LANGUAGE"
SHOTS="$PWD/build/shots-$LANGUAGE"
ENGINE="$PWD/../target/debug/beam-engine"
rm -rf "$DIR" "$SHOTS"
mkdir -p "$SHOTS"
PIDS=()
trap 'for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done' EXIT

for name in "Studio PC" "MacBook Pro"; do
  d="$DIR/$name"
  mkdir -p "$d/config" "$d/downloads"
  echo "{\"device_name\": \"$name\"}" > "$d/config/config.json"
  KIND=desktop
  [[ "$name" == Mac* ]] && KIND=macbook
  BEAM_CONFIG_DIR="$d/config" BEAM_DOWNLOADS="$d/downloads" BEAM_KIND="$KIND" \
    "$ENGINE" --headless --ui-port 0 --turbo-port 0 > "$d/log" 2>&1 &
  PIDS+=($!)
done

PHONE="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
all = [d for r, l in json.load(sys.stdin)["devices"].items() if "iOS" in r for d in l if d["name"].startswith("iPhone")]
print(sorted(all, key=lambda d: ("Pro Max" in d["name"], d["name"]))[-1]["udid"])')"
xcrun simctl bootstatus "$PHONE" -b > /dev/null
xcrun simctl status_bar "$PHONE" override --time 9:41 --batteryLevel 100 --batteryState charged --wifiBars 3 --cellularBars 4 || true

python3 computer.py "$DIR/Studio PC" "$SHOTS" > "$DIR/computer.log" 2>&1 &
PIDS+=($!)
TEST_RUNNER_SHOTS="$SHOTS" TEST_RUNNER_LANGUAGE="$LANGUAGE" xcodebuild test-without-building \
  -project Beam.xcodeproj -scheme Beam -destination "id=$PHONE" -derivedDataPath build/derived \
  -parallel-testing-enabled NO -quiet || {
    cat "$DIR"/*/log "$DIR/computer.log"
    exit 1
  }
ls "$SHOTS"
