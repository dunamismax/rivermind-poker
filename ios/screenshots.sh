#!/usr/bin/env bash
# The App Store's screenshots (P5D.15, docs/ios.md): ScreenshotUITests in an iPhone 17 Pro
# Max simulator of this script's own (1320 x 2868, the 6.9-inch size App Store Connect
# requires), with the status bar set, against a fresh seeded site, into
# ios/AppStore/screenshots/en-US. Run it again after a change to a screen.
#
# RIVERMIND_SCREENSHOT_PORT   the seeded site's port (4390)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
port=${RIVERMIND_SCREENSHOT_PORT:-4390}
simulator="RiverMind Screenshots"
out="$here/AppStore/screenshots/en-US"
logs="$here/DerivedData/logs"
mkdir -p "$logs"

udid=$(xcrun simctl list -j devices available | python3 -c '
import json, sys
for runtime, devices in json.load(sys.stdin)["devices"].items():
    for device in devices:
        if device["name"] == sys.argv[1] and "iOS" in runtime:
            print(device["udid"]); raise SystemExit
' "$simulator")
if [ -z "$udid" ]; then
	runtime=$(xcrun simctl list -j runtimes available | python3 -c '
import json, sys
ios = [r for r in json.load(sys.stdin)["runtimes"] if r["platform"] == "iOS" and r["isAvailable"]]
ios.sort(key=lambda r: [int(p) for p in r["version"].split(".")])
print(ios[-1]["identifier"])')
	udid=$(xcrun simctl create "$simulator" com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max "$runtime")
fi
xcrun simctl boot "$udid" 2>/dev/null || true
xcrun simctl bootstatus "$udid" -b >/dev/null
xcrun simctl status_bar "$udid" override --time 9:41 --dataNetwork wifi --wifiMode active --wifiBars 3 \
	--cellularMode active --cellularBars 4 --batteryState charged --batteryLevel 100
# Each run starts from a fresh install: no guest, no table to rejoin.
xcrun simctl uninstall "$udid" com.rivermindpoker.app 2>/dev/null || true

(cd "$root/web" && pnpm voice:bundle) >"$logs/voice-bundle.log" 2>&1 || { cat "$logs/voice-bundle.log" >&2; exit 1; }
(cd "$root/web" && exec env PORT="$port" SEED=10 node e2e/seeded-server.ts) >"$logs/screenshots-site.log" 2>&1 &
site=$!
trap 'kill "$site" 2>/dev/null || true; xcrun simctl status_bar "$udid" clear || true' EXIT
for _ in $(seq 1 120); do curl -sf -o /dev/null "http://127.0.0.1:$port/healthz" && break; sleep 0.5; done

rm -rf "$out"
mkdir -p "$out"
TEST_RUNNER_RIVERMIND_SEEDED_SERVER="http://127.0.0.1:$port" TEST_RUNNER_RIVERMIND_SCREENSHOTS="$out" \
	xcodebuild test -project "$here/RiverMind.xcodeproj" -scheme RiverMind \
	-destination "id=$udid" -derivedDataPath "$here/DerivedData" \
	-only-testing:RiverMindUITests/ScreenshotUITests -collect-test-diagnostics never \
	-quiet 2>&1 | tee "$logs/screenshots.log"

for png in "$out"/*.png; do
	size=$(sips -g pixelWidth -g pixelHeight "$png" | awk '/pixel/ { printf "%s ", $2 }')
	[ "$size" = "1320 2868 " ] || { echo "$png is $size, not 1320 x 2868" >&2; exit 1; }
	echo "$(basename "$png"): $size"
done
