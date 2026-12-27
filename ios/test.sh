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

PHONE="$(./phone.sh)"
xcrun simctl bootstatus "$PHONE" -b > /dev/null
xcrun simctl status_bar "$PHONE" override --time 9:41 --batteryLevel 100 --batteryState charged --wifiBars 3 --cellularBars 4 || true

python3 -u computer.py "$DIR/Studio PC" "$SHOTS" > "$DIR/computer.log" 2>&1 &
PIDS+=($!)
TEST_RUNNER_SHOTS="$SHOTS" TEST_RUNNER_LANGUAGE="$LANGUAGE" xcodebuild test-without-building \
  -project Beam.xcodeproj -scheme Beam -destination "id=$PHONE" -derivedDataPath build/derived \
  -parallel-testing-enabled NO -resultBundlePath "$DIR/result.xcresult" -quiet || {
    xcrun xcresulttool get test-results tests --path "$DIR/result.xcresult" | grep '"name"' || true
    cat "$DIR"/*/log "$DIR/computer.log"
    for d in "$DIR/Studio PC" "$DIR/MacBook Pro"; do python3 computer.py "$d" || true; done
    exit 1
  }
ls "$SHOTS"
