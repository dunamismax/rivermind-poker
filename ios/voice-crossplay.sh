#!/usr/bin/env bash
# Table voice between the iPhone app and browsers (P5D.10): the app in the Simulator and
# people in Chromium, Firefox and WebKit in one table's voice room. Starts the voice
# service from the source as its test build with a listener at the SFU that holds no key
# (web/voice/check/tap-server.ts), a Node server from web/build that offers voice, runs
# web/e2e/app-voice.crossplay.ts, which seats the three people, puts them in voice and
# names the table, then runs the app's VoiceCrossPlayUITests there. This script then checks
# that the app showed each voice code the browsers shared: with the app in, and after
# WebKit left. The browsers' side checks what the listener kept.
#
#   ios/voice-crossplay.sh              the call, as above
#   ios/voice-crossplay.sh unreachable  the voice service announces an address nothing
#                                       answers at (TEST-NET-1), as a network that blocks
#                                       voice's port leaves it: the app's
#                                       testSaysWhenVoiceCannotConnect must say why voice
#                                       cannot connect while a person in Firefox and the
#                                       app play on
#
# RIVERMIND_VOICE_CROSSPLAY_PORT  the Node server's port (4387); the voice service takes
#                                 the next one and its listener the one after
# RIVERMIND_SIMULATOR             the simulator ("RiverMind Test", as ios/test.sh makes it)
set -euo pipefail

mode=${1:-call}
case "$mode" in call | unreachable) ;; *) echo "usage: ios/voice-crossplay.sh [call|unreachable]" >&2; exit 2 ;; esac

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
port=${RIVERMIND_VOICE_CROSSPLAY_PORT:-4387}
voice_port=$((port + 1))
tap_port=$((port + 2))
simulator=${RIVERMIND_SIMULATOR:-RiverMind Test}
logs="$here/DerivedData/logs"
work=$(mktemp -d)
mkdir -p "$logs"

voice_pid=
server_pid=
web_pid=
cleanup() {
	for pid in "$web_pid" "$server_pid" "$voice_pid"; do
		if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; fi
	done
	rm -rf "$work"
}
trap cleanup EXIT

if [ ! -f "$root/web/build/start.js" ]; then
	echo "web/build is missing: run pnpm build in web/ first" >&2
	exit 1
fi
server="http://127.0.0.1:$port"
secret="the app's voice cross-play"
# Firefox's ICE fails against a media address on loopback alone (docs/voice.md).
lan=$(ipconfig getifaddr en0 || ipconfig getifaddr en1 || true)
media=(VOICE_LISTEN_IPS="127.0.0.1${lan:+,$lan}")
if [ "$mode" = unreachable ]; then
	# Listening on loopback alone and announcing an address no one answers at: signalling
	# works, and no audio can reach the media server, over UDP or TCP.
	media=(VOICE_LISTEN_IPS=127.0.0.1 VOICE_ANNOUNCED_ADDRESS=192.0.2.1)
fi
(cd "$root/web" && exec env HOST=127.0.0.1 PORT="$voice_port" TAP_PORT="$tap_port" \
	RIVERMIND_SECRET="$secret" VOICE_ORIGINS="$server,rivermind-voice://app" VOICE_MEDIA_PORT=0 \
	"${media[@]}" node voice/check/tap-server.ts) \
	>"$logs/voice-crossplay-voice.log" 2>&1 &
voice_pid=$!
(cd "$root/web" && exec env PORT="$port" HOST=127.0.0.1 ORIGIN="$server" RIVERMIND_API=1 \
	RIVERMIND_SECRET="$secret" RIVERMIND_VOICE_URL="http://127.0.0.1:$voice_port" RIVERMIND_VOICE_OFFER=1 \
	RIVERMIND_VOICE_PROXY="http://127.0.0.1:$voice_port" node build/start.js) \
	>"$logs/voice-crossplay-server.log" 2>&1 &
server_pid=$!
for url in "http://127.0.0.1:$voice_port/healthz" "$server/api/config"; do
	for _ in $(seq 1 60); do
		if curl -sf -o /dev/null "$url"; then break; fi
		sleep 0.5
	done
	curl -sf -o /dev/null "$url" || { tail -20 "$logs"/voice-crossplay-*.log >&2; exit 1; }
done

udid=$(xcrun simctl list -j devices available | python3 -c '
import json, sys
for runtime, devices in json.load(sys.stdin)["devices"].items():
    for device in devices:
        if device["name"] == sys.argv[1] and "iOS" in runtime:
            print(device["udid"]); raise SystemExit
' "$simulator")
if [ -z "$udid" ]; then
	echo "no simulator called $simulator: run ios/test.sh app once to make it" >&2
	exit 1
fi
echo "server: $server, voice: $voice_port (listener on $tap_port); simulator: $simulator ($udid)"

# The app first, with its voice page, so it is ready by the time the browsers are in voice.
(cd "$root/web" && pnpm voice:bundle) >"$logs/voice-crossplay-bundle.log" 2>&1
xcodebuild build-for-testing -project "$here/RiverMind.xcodeproj" -scheme RiverMind \
	-destination "id=$udid" -derivedDataPath "$here/DerivedData" -quiet >"$logs/voice-crossplay-build.log" 2>&1

(cd "$root/web" && exec env CROSSPLAY_URL="$server" CROSSPLAY_TABLE_FILE="$work/table.json" \
	CROSSPLAY_RESULTS="$work/results.json" CROSSPLAY_DONE_FILE="$work/done" \
	CROSSPLAY_TAP_URL="http://127.0.0.1:$tap_port" CROSSPLAY_UNREACHABLE="$([ "$mode" = unreachable ] && echo 1)" \
	pnpm exec playwright test --config playwright.crossplay.config.ts app-voice) \
	>"$logs/voice-crossplay-web.log" 2>&1 &
web_pid=$!
for _ in $(seq 1 360); do
	if [ -s "$work/table.json" ]; then break; fi
	if ! kill -0 "$web_pid" 2>/dev/null; then cat "$logs/voice-crossplay-web.log" >&2; exit 1; fi
	sleep 0.5
done
table=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["tableId"])' "$work/table.json")
names=$(python3 -c 'import json, sys; print("|".join(json.load(open(sys.argv[1]))["names"]))' "$work/table.json")
echo "table: $table, with $names"

# A fresh install each run: a new guest, and a voice page that remembers no choice.
xcrun simctl uninstall "$udid" com.rivermindpoker.app 2>/dev/null || true
status=0
if [ "$mode" = unreachable ]; then
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_UNREACHABLE=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testSaysWhenVoiceCannotConnect
else
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_CROSSPLAY=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testTalksWithPeopleInBrowsers
fi
env "$test_flag" TEST_RUNNER_RIVERMIND_SERVER="$server" \
	TEST_RUNNER_RIVERMIND_JOIN_TABLE="$table" TEST_RUNNER_RIVERMIND_CROSSPLAY_NAMES="$names" \
	xcodebuild test-without-building \
	-project "$here/RiverMind.xcodeproj" -scheme RiverMind -destination "id=$udid" \
	-derivedDataPath "$here/DerivedData" -collect-test-diagnostics never -only-testing:"$only" \
	>"$logs/voice-crossplay-app.log" 2>&1 || status=$?
touch "$work/done"
web_status=0
wait "$web_pid" || web_status=$?
web_pid=
if [ "$status" -ne 0 ] || [ "$web_status" -ne 0 ]; then
	grep -E "error:|failed|VOICE-CODE" "$logs/voice-crossplay-app.log" >&2 || true
	tail -40 "$logs/voice-crossplay-web.log" >&2
	[ -f "$work/results.json" ] && cat "$work/results.json" >&2
	echo "voice cross-play failed: the app $status, the browsers $web_status" >&2
	exit 1
fi

if [ "$mode" = unreachable ]; then
	grep -E "^VOICE-(FAILURE|HANDS)" "$logs/voice-crossplay-app.log"
	python3 - "$work/results.json" <<'EOF2'
import json, sys
r = json.load(open(sys.argv[1]))
print(f"voice cross-play (unreachable): the app said why voice could not connect, and Firefox saw hands #{r['handBefore']} to #{r['handAfter']} meanwhile")
EOF2
	exit 0
fi

# The app showed the code all four shared, then the one the three left shared.
python3 - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF'
import json, sys
web = json.load(open(sys.argv[1]))
line = next(l for l in open(sys.argv[2]) if l.startswith("VOICE-CODES "))
app = json.loads(line[len("VOICE-CODES "):])
for key in ("withApp", "afterLeave"):
    if web[key] not in app:
        sys.exit(f"the app never showed the code the browsers shared ({key}): {web[key]}; the app: {app}")
if app.index(web["withApp"]) > app.index(web["afterLeave"]):
    sys.exit(f"the app showed the codes out of order: {app}")
if len({web["before"], web["withApp"], web["afterLeave"], web["afterApp"]}) != 4:
    sys.exit(f"a code stayed the same as the group changed: {web}")
for one in web.get("tap", []):
    print(f"listener: producer {one['producer'][:8]}, {one['packets']} packets, senders {one['senders']}, "
          f"{one['unsealed']} unsealed, decoded {one['decoded']}")
print(f"voice cross-play: the app (seat {web['appSeat']}) shared “{web['withApp']}” with Chromium, "
      f"Firefox and WebKit, then “{web['afterLeave']}” once WebKit left; Firefox heard the app speak; "
      f"after the app left, “{web['afterApp']}”")
EOF
