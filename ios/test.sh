#!/usr/bin/env bash
# Runs the iPhone app in the simulator against two real copies of Beam on this Mac.
#   ios/test.sh [en|he] [iphone|ipad]     pictures of the screens end up in ios/build/shots-*
set -euo pipefail
cd "$(dirname "$0")"
LANGUAGE="${1:-en}"
DEVICE="${2:-iphone}"
DIR="$PWD/build/test-$DEVICE-$LANGUAGE"
SHOTS="$PWD/build/shots-$DEVICE-$LANGUAGE"
ENGINE="$PWD/../target/debug/beam-engine"
rm -rf "$DIR" "$SHOTS"
mkdir -p "$SHOTS"
PIDS=()
trap 'for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done' EXIT

# A port each. The simulator shares this Mac's network, and what is sent straight to a port
# that several programs share reaches only one of them.
PORT=28100
for name in "Studio PC" "MacBook Pro"; do
  PORT=$((PORT + 1))
  d="$DIR/$name"
  mkdir -p "$d/config" "$d/downloads"
  echo "{\"device_name\": \"$name\"}" > "$d/config/config.json"
  KIND=desktop
  [[ "$name" == Mac* ]] && KIND=macbook
  BEAM_DISCOVERY_PORT=$PORT BEAM_CONFIG_DIR="$d/config" BEAM_DOWNLOADS="$d/downloads" BEAM_KIND="$KIND" \
    "$ENGINE" --headless --ui-port 0 --turbo-port 0 > "$d/log" 2>&1 &
  PIDS+=($!)
done

PHONE="$(./phone.sh print "$DEVICE")"
xcrun simctl bootstatus "$PHONE" -b > /dev/null
xcrun simctl status_bar "$PHONE" override --time 9:41 --batteryLevel 100 --batteryState charged --wifiBars 3 --cellularBars 4 || true

python3 -u computer.py "$DIR/Studio PC" "$SHOTS" > "$DIR/computer.log" 2>&1 &
PIDS+=($!)
TEST_RUNNER_SHOTS="$SHOTS" TEST_RUNNER_LANGUAGE="$LANGUAGE" xcodebuild test-without-building \
  -project Beam.xcodeproj -scheme Beam -destination "id=$PHONE" -derivedDataPath build/derived \
  -parallel-testing-enabled NO -resultBundlePath "$DIR/result.xcresult" -quiet || {
    xcrun xcresulttool get test-results tests --path "$DIR/result.xcresult" | grep '"name"' || true
    cat "$DIR"/*/log "$DIR/computer.log"
    uptime
    # What the app was doing, kept with the pictures.
    xcrun simctl spawn "$PHONE" log show --last 6m --style compact --predicate 'process == "Beam"' > "$SHOTS/app.log" 2>&1 || true
    for d in "$DIR/Studio PC" "$DIR/MacBook Pro"; do python3 computer.py "$d" || true; done
    exit 1
  }
ls "$SHOTS"
