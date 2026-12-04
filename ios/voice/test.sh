#!/usr/bin/env bash
# The native voice media's checks (P8.2): builds RiverMindMedia if it is
# missing (build-apple.sh), starts the check server (a mediasoup Router with the
# site's SFrame listening at it, web/voice/check/native-media-server.ts) and runs
# the Swift package's tests in a simulator of its own, since WebRTC.xcframework
# has no Mac slice. Needs web/'s packages installed (pnpm install).
#
#   ios/voice/test.sh
#
# RIVERMIND_MEDIA_PORT       the check server's port (4398)
# RIVERMIND_MEDIA_SIMULATOR  the simulator's name ("RiverMind Media Test"), made if missing
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
port=${RIVERMIND_MEDIA_PORT:-4398}
simulator=${RIVERMIND_MEDIA_SIMULATOR:-RiverMind Media Test}
logs="$here/.deps/logs"
mkdir -p "$logs"

if [ ! -d "$here/swift/Frameworks/RiverMindMedia.xcframework" ] || [ ! -d "$here/swift/Frameworks/WebRTC.xcframework" ]; then
	"$here/build-apple.sh"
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

udid=$(node "$root/ios/simulator.mjs" udid "$simulator")
if [ -z "$udid" ]; then
	runtime=$(node "$root/ios/simulator.mjs" runtime)
	udid=$(xcrun simctl create "$simulator" com.apple.CoreSimulator.SimDeviceType.iPhone-17 "$runtime")
fi
xcrun simctl boot "$udid" 2>/dev/null || true
xcrun simctl bootstatus "$udid" -b >/dev/null

cd "$here/swift"
set +e
TEST_RUNNER_RIVERMIND_NATIVE_MEDIA_SERVER="http://127.0.0.1:$port" \
	xcodebuild test -scheme RiverMindMedia -destination "id=$udid" \
	-derivedDataPath "$here/.deps/DerivedData" -collect-test-diagnostics never \
	OTHER_SWIFT_FLAGS='$(inherited) -warnings-as-errors' > "$logs/test.log" 2>&1
status=$?
set -e
grep -E "error:|warning:|Test run|Test .*(passed|failed)|native media:|\*\* TEST" "$logs/test.log" || true
exit "$status"
