#!/usr/bin/env bash
# The native voice's checks (P8.2), in a simulator of its own, since
# WebRTC.xcframework has no Mac slice. Builds RiverMindMedia (build-apple.sh) and
# the MLS member (../mls/build-apple.sh) first (frameworks.sh). Needs web/'s
# packages installed (pnpm install).
#
#   ios/voice/test.sh        the media (RiverMindMediaTests): starts the check
#                            server (a mediasoup Router with the site's SFrame
#                            listening at it, web/voice/check/native-media-server.ts)
#                            and the voice session's own tests (RiverMindVoiceTests)
#   ios/voice/test.sh room   the voice session in one room with browsers: starts
#                            web/voice/check/native-room.native.ts (a person in
#                            Chromium and one in Firefox in a table's voice room on
#                            the voice service) and runs NativeRoomTests against it
#
# RIVERMIND_MEDIA_PORT       the check server's port (4398)
# RIVERMIND_NATIVE_ROOM_PORT the room check's port for the app (4390)
# RIVERMIND_MEDIA_SIMULATOR  the simulator's name ("RiverMind Media Test"), made if missing
# RIVERMIND_NATIVE_ROOM_AUDIO phone: the room check on the phone's own audio device (the
#                            Simulator's speaker, a tone for the microphone), as the app has it
set -euo pipefail

mode=${1:-media}
case "$mode" in media | room) ;; *) echo "usage: ios/voice/test.sh [media|room]" >&2; exit 2 ;; esac

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
port=${RIVERMIND_MEDIA_PORT:-4398}
room_port=${RIVERMIND_NATIVE_ROOM_PORT:-4390}
simulator=${RIVERMIND_MEDIA_SIMULATOR:-RiverMind Media Test}
logs="$here/.deps/logs"
mkdir -p "$logs"

# Both builds are incremental: quick once made, and never stale after a change.
"$here/frameworks.sh" "$logs/frameworks.log"

udid=$(node "$root/ios/simulator.mjs" udid "$simulator")
if [ -z "$udid" ]; then
	runtime=$(node "$root/ios/simulator.mjs" runtime)
	udid=$(xcrun simctl create "$simulator" com.apple.CoreSimulator.SimDeviceType.iPhone-17 "$runtime")
fi
xcrun simctl boot "$udid" 2>/dev/null || true
xcrun simctl bootstatus "$udid" -b >/dev/null

# Warnings in this package's own sources fail the run. Not -warnings-as-errors
# in OTHER_SWIFT_FLAGS: Xcode 26 builds the local packages it depends on
# (RiverMindKit, RiverMindMLS) with -suppress-warnings, and swiftc refuses both.
own_warnings() {
	if grep -E "^$here/(swift|bridge)/[^:]+:[0-9]+:[0-9]+: warning:" "$1" | sort -u >&2; then
		echo "warnings in ios/voice: fix them" >&2
		exit 1
	fi
}

if [ "$mode" = room ]; then
	if curl -s -o /dev/null "http://127.0.0.1:$room_port/"; then
		echo "something already answers on 127.0.0.1:$room_port: stop it or set RIVERMIND_NATIVE_ROOM_PORT" >&2
		exit 1
	fi
	cd "$here/swift"
	xcodebuild build-for-testing -scheme RiverMindMedia-Package -destination "id=$udid" \
		-derivedDataPath "$here/.deps/DerivedData" \
		> "$logs/room-build.log" 2>&1 || { grep -E "error:" "$logs/room-build.log" >&2; exit 1; }
	own_warnings "$logs/room-build.log"
	(cd "$root/web" && exec env NATIVE_ROOM_PORT="$room_port" pnpm exec playwright test \
		--config playwright.voice-native.config.ts) > "$logs/room-browsers.log" 2>&1 &
	browsers=$!
	trap 'kill $browsers 2>/dev/null || true' EXIT
	for _ in $(seq 1 240); do
		if curl -s -o /dev/null "http://127.0.0.1:$room_port/"; then break; fi
		if ! kill -0 "$browsers" 2>/dev/null; then cat "$logs/room-browsers.log" >&2; exit 1; fi
		sleep 0.5
	done
	set +e
	TEST_RUNNER_RIVERMIND_NATIVE_ROOM="http://127.0.0.1:$room_port" TEST_RUNNER_RIVERMIND_NATIVE_ROOM_AUDIO="${RIVERMIND_NATIVE_ROOM_AUDIO:-}" \
		xcodebuild test-without-building -scheme RiverMindMedia-Package -destination "id=$udid" \
		-derivedDataPath "$here/.deps/DerivedData" -collect-test-diagnostics never \
		-only-testing:RiverMindVoiceTests/NativeRoomTests > "$logs/room-test.log" 2>&1
	status=$?
	wait "$browsers"
	browser_status=$?
	set -e
	grep -E "error:|Test run|Test .*(passed|failed)|native room:|\*\* TEST|Expectation failed" "$logs/room-test.log" || true
	grep -E "native room\]|passed|failed|Error|expect" "$logs/room-browsers.log" | tail -40 || true
	if [ "$status" -ne 0 ] || [ "$browser_status" -ne 0 ]; then exit 1; fi
	exit 0
fi

if curl -sf -o /dev/null "http://127.0.0.1:$port/router"; then
	echo "something already answers on 127.0.0.1:$port: stop it or set RIVERMIND_MEDIA_PORT" >&2
	exit 1
fi
server_pid=
# By its port too: `node` on PATH may be a version manager's shim, whose pid
# is not the server's.
cleanup() {
	if [ -n "$server_pid" ]; then kill "$server_pid" 2>/dev/null || true; fi
	lsof -t -iTCP:"$port" -sTCP:LISTEN 2>/dev/null | xargs kill 2>/dev/null || true
}
trap cleanup EXIT
PORT=$port node "$root/web/voice/check/native-media-server.ts" > "$logs/server.log" 2>&1 &
server_pid=$!
for _ in $(seq 1 60); do
	if curl -sf -o /dev/null "http://127.0.0.1:$port/router"; then break; fi
	if ! kill -0 "$server_pid" 2>/dev/null; then cat "$logs/server.log" >&2; exit 1; fi
	sleep 0.5
done

cd "$here/swift"
set +e
TEST_RUNNER_RIVERMIND_NATIVE_MEDIA_SERVER="http://127.0.0.1:$port" \
	xcodebuild test -scheme RiverMindMedia-Package -destination "id=$udid" \
	-derivedDataPath "$here/.deps/DerivedData" -collect-test-diagnostics never > "$logs/test.log" 2>&1
status=$?
set -e
grep -E "error:|warning:|Test run|Test .*(passed|failed)|native media:|\*\* TEST" "$logs/test.log" || true
if [ "$status" -eq 0 ]; then own_warnings "$logs/test.log"; fi
exit "$status"
