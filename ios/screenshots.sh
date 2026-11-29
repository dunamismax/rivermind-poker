#!/usr/bin/env bash
# The App Store's screenshots (P5D.15, docs/ios.md): ScreenshotUITests in an iPhone 17 Pro
# Max simulator of this script's own (1320 x 2868, the 6.9-inch size App Store Connect
# requires) into ios/AppStore/screenshots/en-US, and in an iPad Pro 13-inch one (2064 x 2752,
# the 13-inch size it requires of an app that runs on an iPad, P5D.12) into en-US/ipad, each
# with the status bar set and against a fresh seeded site. Run it again after a change to a
# screen.
#
# RIVERMIND_SCREENSHOT_PORT   the seeded site's port (4390)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
port=${RIVERMIND_SCREENSHOT_PORT:-4390}
out="$here/AppStore/screenshots/en-US"
logs="$here/DerivedData/logs"
mkdir -p "$logs"

# Shoots on the simulator $1 (made as device type $2 if missing) into $3, and checks that
# every screenshot is $4 pixels.
shoot() {
	local simulator=$1 device_type=$2 into=$3 expected=$4
	local udid runtime site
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
		udid=$(xcrun simctl create "$simulator" "$device_type" "$runtime")
	fi
	xcrun simctl boot "$udid" 2>/dev/null || true
	xcrun simctl bootstatus "$udid" -b >/dev/null
	xcrun simctl status_bar "$udid" override --time 9:41 --dataNetwork wifi --wifiMode active --wifiBars 3 \
		--cellularMode active --cellularBars 4 --batteryState charged --batteryLevel 100
	# Each run starts from a fresh install and a fresh site: no guest, no table to rejoin,
	# and the first table deals from the first seed.
	xcrun simctl uninstall "$udid" com.rivermindpoker.app 2>/dev/null || true
	(cd "$root/web" && exec env PORT="$port" SEED=10 node e2e/seeded-server.ts) >"$logs/screenshots-site.log" 2>&1 &
	site=$!
	for _ in $(seq 1 120); do curl -sf -o /dev/null "http://127.0.0.1:$port/healthz" && break; sleep 0.5; done
	mkdir -p "$into"
	local status=0
	TEST_RUNNER_RIVERMIND_SEEDED_SERVER="http://127.0.0.1:$port" TEST_RUNNER_RIVERMIND_SCREENSHOTS="$into" \
		xcodebuild test -project "$here/RiverMind.xcodeproj" -scheme RiverMind \
		-destination "id=$udid" -derivedDataPath "$here/DerivedData" \
		-only-testing:RiverMindUITests/ScreenshotUITests -collect-test-diagnostics never \
		-quiet 2>&1 | tee "$logs/screenshots.log" || status=$?
	kill "$site" 2>/dev/null || true
	wait "$site" 2>/dev/null || true
	xcrun simctl status_bar "$udid" clear || true
	[ "$status" -eq 0 ] || exit "$status"
	for png in "$into"/*.png; do
		size=$(sips -g pixelWidth -g pixelHeight "$png" | awk '/pixel/ { printf "%s ", $2 }')
		[ "$size" = "$expected " ] || { echo "$png is $size, not $expected" >&2; exit 1; }
		echo "$(basename "$png"): $size"
	done
}

(cd "$root/web" && pnpm voice:bundle) >"$logs/voice-bundle.log" 2>&1 || { cat "$logs/voice-bundle.log" >&2; exit 1; }
rm -rf "$out"
shoot "RiverMind Screenshots" com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max "$out" "1320 2868"
shoot "RiverMind Screenshots iPad" com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M5-12GB "$out/ipad" "2064 2752"
