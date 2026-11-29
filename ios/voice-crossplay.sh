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
#   ios/voice-crossplay.sh controls     people in Firefox and Chromium are in voice when the
#                                       app joins; the browsers' side kills the voice
#                                       service's media worker, and the app must be back in
#                                       a new group by itself; then the app's
#                                       testControlsReachTheBrowser works mute, deafen,
#                                       Firefox's mute and volume, listen only and push to
#                                       talk, and this script matches each with what Firefox
#                                       showed of the app's seat and heard of it
#   ios/voice-crossplay.sh network      the audio goes through a relay on this Mac's LAN
#                                       address (web/voice/check/relay.ts); once Firefox
#                                       hears the app, the network goes for six seconds and
#                                       comes back as another, and the app's
#                                       testComesBackAfterTheNetworkChanges must end back
#                                       in the browsers' group, heard and hearing
#   ios/voice-crossplay.sh full         the voice service takes two people, Firefox and
#                                       Chromium; the app's testSaysWhenVoiceIsFull must say
#                                       voice is full (4503's word) and play on, and the two
#                                       keep their group
#
# RIVERMIND_VOICE_CROSSPLAY_PORT  the Node server's port (4387); the voice service takes
#                                 the next one and its listener the one after
# RIVERMIND_SIMULATOR             the simulator ("RiverMind Test", as ios/test.sh makes it)
set -euo pipefail

mode=${1:-call}
case "$mode" in call | unreachable | controls | network | full) ;; *) echo "usage: ios/voice-crossplay.sh [call|unreachable|controls|network|full]" >&2; exit 2 ;; esac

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
if [ "$mode" = full ]; then media+=(VOICE_MAX_PEOPLE=2); fi
relay=
if [ "$mode" = network ]; then
	# The media port on loopback alone, and the relay in front of it on the LAN address,
	# which the service announces: every packet of audio goes through the relay.
	if [ -z "$lan" ]; then echo "the network run needs a LAN address" >&2; exit 1; fi
	relay="$lan:$((port + 3))"
	media=(VOICE_LISTEN_IPS=127.0.0.1 VOICE_MEDIA_PORT=$((port + 3)) VOICE_ANNOUNCED_ADDRESS="$lan")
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
	CROSSPLAY_TAP_URL="http://127.0.0.1:$tap_port" CROSSPLAY_MODE="$mode" CROSSPLAY_VOICE_PID="$voice_pid" CROSSPLAY_RELAY="$relay" \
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
case "$mode" in
unreachable)
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_UNREACHABLE=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testSaysWhenVoiceCannotConnect
	;;
controls)
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_CONTROLS=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testControlsReachTheBrowser
	;;
network)
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_NETWORK=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testComesBackAfterTheNetworkChanges
	;;
full)
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_FULL=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testSaysWhenVoiceIsFull
	;;
*)
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_CROSSPLAY=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testTalksWithPeopleInBrowsers
	;;
esac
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
if [ -f "$work/results.json" ]; then cp "$work/results.json" "$logs/voice-crossplay-results.json"; fi
if [ "$status" -ne 0 ] || [ "$web_status" -ne 0 ]; then
	grep -E "error:|failed|VOICE-" "$logs/voice-crossplay-app.log" >&2 || true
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

if [ "$mode" = full ]; then
	grep -E "^VOICE-(FAILURE|HANDS)" "$logs/voice-crossplay-app.log"
	python3 - "$work/results.json" <<'EOF2'
import json, sys
r = json.load(open(sys.argv[1]))
print(f"voice cross-play (full): the app was refused and said so; Firefox and Chromium kept “{r['after']}” "
      f"and the table dealt hands #{r['handBefore']} to #{r['handAfter']}")
EOF2
	exit 0
fi

if [ "$mode" = network ]; then
	python3 - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF2'
import json, sys
web = json.load(open(sys.argv[1]))
log = open(sys.argv[2]).read().splitlines()
codes = json.loads(next(l for l in log if l.startswith("VOICE-CODES "))[len("VOICE-CODES "):])
if not codes or codes[-1] != web["after"]:
    sys.exit(f"the app ended on another code than the browsers' {web['after']}: {codes}")
if web["withApp"] not in codes:
    sys.exit(f"the app never showed the code it joined with, {web['withApp']}: {codes}")
back = (web["heardAgainAt"] - web["goneAt"] - web["gapMs"]) / 1000
rung = ("ICE again on the same session: the group and its code stood" if web["after"] == web["withApp"]
        else "a new session: the group moved to a new code")
cut = [l for l in log if l.startswith("VOICE-RECONNECTING ")]
print(f"voice cross-play (network): {web['gapMs'] / 1000:.0f} s without a network, then another; "
      f"Firefox heard the app again {back:.1f} s after it came back, by {rung}; the app showed {codes}"
      f"{' and said it was cut off' if cut else ''}; relayed {web['relayedAfter']}")
EOF2
	exit 0
fi

if [ "$mode" = controls ]; then
	python3 - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF2'
import json, sys
web = json.load(open(sys.argv[1]))
log = open(sys.argv[2]).read().splitlines()
codes = json.loads(next(l for l in log if l.startswith("VOICE-CODES "))[len("VOICE-CODES "):])
# The app showed the group's code with it in, then the new one after the worker died.
for key in ("withApp", "afterKill"):
    if web[key] not in codes:
        sys.exit(f"the app never showed the code the browsers shared ({key}): {web[key]}; the app: {codes}")
if codes.index(web["withApp"]) > codes.index(web["afterKill"]):
    sys.exit(f"the app showed the codes out of order: {codes}")
back = (web["heardAgainAt"] - web["killedAt"]) / 1000
at = {" ".join(l.split()[1:5]): int(l.split()[5]) for l in log if l.startswith("VOICE-CODE ")}
app_back = (at[web["afterKill"]] - web["killedAt"]) / 1000
steps = [(l.split()[1], int(l.split()[2])) for l in log if l.startswith("VOICE-STEP ")]
timeline = web["timeline"]
# What Firefox must see of the app in each step, judged from two seconds after the step
# began, for the change to reach it, until the app's eight seconds in it end (the next
# control is worked after them): whether it hears the app, and what the seat shows (None:
# anything).
want = {
    "talking": (True, "talking"),
    "muted": (False, "muted"),
    "deafened": (False, "deafened"),
    "mutedFirefox": (True, "talking"),
    "quietFirefox": (True, "talking"),
    "listening": (False, "listening"),
    "pushIdle": (False, None),
    "pushHeld": (True, "talking"),
    "pushReleased": (False, None),
}
problems = []
for (name, start), (_, end) in zip(steps, steps[1:]):
    end = min(end, start + 8000)
    seen = [s for s in timeline if start + 2000 <= s["t"] <= end]
    if not seen:
        problems.append(f"{name}: Firefox recorded nothing")
        continue
    hears, state = want[name]
    heard = sum(s["speaking"] for s in seen)
    states = sorted({str(s["state"]) for s in seen})
    if hears and heard == 0:
        problems.append(f"{name}: Firefox never heard the app")
    if not hears and heard:
        problems.append(f"{name}: Firefox heard the app in {heard} of {len(seen)} samples")
    if state and states != [state]:
        problems.append(f"{name}: Firefox showed the app's seat as {states}")
    print(f"  {name:13} {(end - start) / 1000:4.1f} s: Firefox heard the app in {heard:2} of {len(seen):2} samples, seat {', '.join(states)}")
if problems:
    sys.exit("voice cross-play (controls): " + "; ".join(problems))
print(f"voice cross-play (controls): after the media worker died, the app showed the new code “{web['afterKill']}” "
      f"{app_back:.1f} s later and Firefox heard it again after {back:.1f} s; each control did to Firefox what it does on the site")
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
