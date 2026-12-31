#!/usr/bin/env bash
# Prints the simulator the tests use: the largest iPhone there is, or iPad with "ipad" as the
# second word. "boot" as the first starts it too.
set -euo pipefail
KIND=iPhone
[[ "${2:-}" == ipad ]] && KIND=iPad
PHONE="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
phones = [d for r, l in json.load(sys.stdin)["devices"].items() if "iOS" in r for d in l if d["name"].startswith(sys.argv[1])]
print(sorted(phones, key=lambda d: ("Pro-Max" in d["deviceTypeIdentifier"] or "13-inch" in d["deviceTypeIdentifier"], d["deviceTypeIdentifier"]))[-1]["udid"])' $KIND)"
[[ "${1:-}" == boot ]] && xcrun simctl boot "$PHONE"
echo "$PHONE"
