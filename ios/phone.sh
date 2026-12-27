#!/usr/bin/env bash
# Prints the simulator the tests use: the largest iPhone there is. "boot" starts it too.
set -euo pipefail
PHONE="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
phones = [d for r, l in json.load(sys.stdin)["devices"].items() if "iOS" in r for d in l if d["name"].startswith("iPhone")]
print(sorted(phones, key=lambda d: ("Pro Max" in d["name"], d["name"]))[-1]["udid"])')"
[[ "${1:-}" == boot ]] && xcrun simctl boot "$PHONE"
echo "$PHONE"
