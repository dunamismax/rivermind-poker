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
#   ios/voice-crossplay.sh background  (P8.2) the app talks with Firefox and Chromium, goes
#                                       to the background for twenty seconds as when the
#                                       screen locks, comes back and leaves voice: Firefox
#                                       must hear it throughout, and nothing once it left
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
case "$mode" in call | unreachable | controls | background | network | full) ;; *) echo "usage: ios/voice-crossplay.sh [call|unreachable|controls|background|network|full]" >&2; exit 2 ;; esac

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

udid=$(node "$here/simulator.mjs" udid "$simulator")
if [ -z "$udid" ]; then
	echo "no simulator called $simulator: run ios/test.sh app once to make it" >&2
	exit 1
fi
echo "server: $server, voice: $voice_port (listener on $tap_port); simulator: $simulator ($udid)"

# The app first, so it is ready by the time the browsers are in voice: its native voice
# (P8.2) needs the media and MLS frameworks built.
[ -d "$here/voice/swift/Frameworks/WebRTC.xcframework" ] || "$here/voice/build-apple.sh" >"$logs/voice-crossplay-media.log" 2>&1
[ -d "$here/mls/swift/Frameworks/RiverMindMLS.xcframework" ] || "$here/mls/build-apple.sh" >"$logs/voice-crossplay-mls.log" 2>&1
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
table=$(node -p 'require(process.argv[1]).tableId' "$work/table.json")
names=$(node -p 'require(process.argv[1]).names.join("|")' "$work/table.json")
echo "table: $table, with $names"

# A fresh install each run: a new guest, and a voice page that remembers no choice.
# Boot the simulator first: `simctl uninstall` fails silently while it is shut down.
xcrun simctl boot "$udid" 2>/dev/null || true
xcrun simctl bootstatus "$udid" -b >/dev/null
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
background)
	test_flag=TEST_RUNNER_RIVERMIND_VOICE_BACKGROUND=1
	only=RiverMindUITests/VoiceCrossPlayUITests/testKeepsTalkingInTheBackground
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
	node - "$work/results.json" <<'EOF2'
const r = JSON.parse(require('node:fs').readFileSync(process.argv[2], 'utf8'));
console.log(`voice cross-play (unreachable): the app said why voice could not connect, and Firefox saw hands #${r.handBefore} to #${r.handAfter} meanwhile`);
EOF2
	exit 0
fi

if [ "$mode" = full ]; then
	grep -E "^VOICE-(FAILURE|HANDS)" "$logs/voice-crossplay-app.log"
	node - "$work/results.json" <<'EOF2'
const r = JSON.parse(require('node:fs').readFileSync(process.argv[2], 'utf8'));
console.log(`voice cross-play (full): the app was refused and said so; Firefox and Chromium kept “${r.after}” ` +
	`and the table dealt hands #${r.handBefore} to #${r.handAfter}`);
EOF2
	exit 0
fi

if [ "$mode" = network ]; then
	node - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF2'
const fs = require('node:fs');
const fail = (message) => { console.error(message); process.exit(1); };
const web = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const log = fs.readFileSync(process.argv[3], 'utf8').split(/\r?\n/);
const codes = JSON.parse(log.find((l) => l.startsWith('VOICE-CODES ')).slice('VOICE-CODES '.length));
if (!codes.length || codes.at(-1) !== web.after) fail(`the app ended on another code than the browsers' ${web.after}: ${JSON.stringify(codes)}`);
if (!codes.includes(web.withApp)) fail(`the app never showed the code it joined with, ${web.withApp}: ${JSON.stringify(codes)}`);
const back = (web.heardAgainAt - web.goneAt - web.gapMs) / 1000;
const rung = web.after === web.withApp ? 'ICE again on the same session: the group and its code stood'
	: 'a new session: the group moved to a new code';
const cut = log.filter((l) => l.startsWith('VOICE-RECONNECTING '));
console.log(`voice cross-play (network): ${(web.gapMs / 1000).toFixed(0)} s without a network, then another; ` +
	`Firefox heard the app again ${back.toFixed(1)} s after it came back, by ${rung}; the app showed ${JSON.stringify(codes)}` +
	`${cut.length ? ' and said it was cut off' : ''}; relayed ${JSON.stringify(web.relayedAfter)}`);
EOF2
	exit 0
fi

if [ "$mode" = background ]; then
	node - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF2'
const fs = require('node:fs');
const fail = (message) => { console.error(message); process.exit(1); };
const web = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const log = fs.readFileSync(process.argv[3], 'utf8').split(/\r?\n/);
const words = (l) => l.trim().split(/\s+/);
const steps = log.filter((l) => l.startsWith('VOICE-STEP ')).map((l) => [words(l)[1], Number(words(l)[2])]);
// What Firefox must see of the app in each step, from two seconds after it began to its
// end: whether it hears the app, the share of samples that must hear it, and the seat.
// The moment of leaving, while the room closes, is not judged.
const want = { talking: [true, 0.8, 'talking'], background: [true, 0.8, 'talking'], back: [true, 0.8, 'talking'], leaving: null, left: [false, 0, 'out'] };
const problems = [];
for (let i = 0; i + 1 < steps.length; i++) {
	const [name, start] = steps[i];
	const end = steps[i + 1][1];
	const seen = web.timeline.filter((s) => start + 2000 <= s.t && s.t <= end);
	if (want[name] === null) continue;
	if (!seen.length) { problems.push(`${name}: Firefox recorded nothing`); continue; }
	const [hears, share, state] = want[name];
	const heard = seen.filter((s) => s.speaking).length;
	const states = [...new Set(seen.map((s) => String(s.state ?? 'out')))].sort();
	if (hears && heard < share * seen.length) problems.push(`${name}: Firefox heard the app in ${heard} of ${seen.length} samples`);
	if (!hears && heard) problems.push(`${name}: Firefox heard the app in ${heard} of ${seen.length} samples`);
	if (!(states.length === 1 && states[0] === state)) problems.push(`${name}: Firefox showed the app's seat as ${JSON.stringify(states)}`);
	console.log(`  ${name.padEnd(11)} ${((end - start) / 1000).toFixed(1).padStart(5)} s: Firefox heard the app in ${String(heard).padStart(3)} of ${String(seen.length).padStart(3)} samples, seat ${states.join(', ')}`);
}
if (problems.length) fail('voice cross-play (background): ' + problems.join('; '));
console.log('voice cross-play (background): Firefox heard the app in front, in the background and back again, on one code; nothing once it left voice');
EOF2
	exit 0
fi

if [ "$mode" = controls ]; then
	node - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF2'
const fs = require('node:fs');
const fail = (message) => { console.error(message); process.exit(1); };
const web = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const log = fs.readFileSync(process.argv[3], 'utf8').split(/\r?\n/);
const words = (l) => l.trim().split(/\s+/);
const codes = JSON.parse(log.find((l) => l.startsWith('VOICE-CODES ')).slice('VOICE-CODES '.length));
// The app showed the group's code with it in, then the new one after the worker died.
for (const key of ['withApp', 'afterKill']) {
	if (!codes.includes(web[key])) fail(`the app never showed the code the browsers shared (${key}): ${web[key]}; the app: ${JSON.stringify(codes)}`);
}
if (codes.indexOf(web.withApp) > codes.indexOf(web.afterKill)) fail(`the app showed the codes out of order: ${JSON.stringify(codes)}`);
const back = (web.heardAgainAt - web.killedAt) / 1000;
const at = Object.fromEntries(log.filter((l) => l.startsWith('VOICE-CODE ')).map((l) => [words(l).slice(1, 5).join(' '), Number(words(l)[5])]));
const appBack = (at[web.afterKill] - web.killedAt) / 1000;
const steps = log.filter((l) => l.startsWith('VOICE-STEP ')).map((l) => [words(l)[1], Number(words(l)[2])]);
const timeline = web.timeline;
// What Firefox must see of the app in each step, judged from two seconds after the step
// began, for the change to reach it, until the app's eight seconds in it end (the next
// control is worked after them): whether it hears the app, and what the seat shows (null:
// anything).
const want = {
	talking: [true, 'talking'],
	muted: [false, 'muted'],
	deafened: [false, 'deafened'],
	mutedFirefox: [true, 'talking'],
	quietFirefox: [true, 'talking'],
	listening: [false, 'listening'],
	pushIdle: [false, null],
	pushHeld: [true, 'talking'],
	pushReleased: [false, null]
};
const problems = [];
for (let i = 0; i + 1 < steps.length; i++) {
	const [name, start] = steps[i];
	const end = Math.min(steps[i + 1][1], start + 8000);
	const seen = timeline.filter((s) => start + 2000 <= s.t && s.t <= end);
	if (!seen.length) {
		problems.push(`${name}: Firefox recorded nothing`);
		continue;
	}
	const [hears, state] = want[name];
	const heard = seen.filter((s) => s.speaking).length;
	const states = [...new Set(seen.map((s) => String(s.state ?? 'None')))].sort();
	if (hears && heard === 0) problems.push(`${name}: Firefox never heard the app`);
	if (!hears && heard) problems.push(`${name}: Firefox heard the app in ${heard} of ${seen.length} samples`);
	if (state && !(states.length === 1 && states[0] === state)) problems.push(`${name}: Firefox showed the app's seat as ${JSON.stringify(states)}`);
	console.log(`  ${name.padEnd(13)} ${((end - start) / 1000).toFixed(1).padStart(4)} s: Firefox heard the app in ${String(heard).padStart(2)} of ${String(seen.length).padStart(2)} samples, seat ${states.join(', ')}`);
}
if (problems.length) fail('voice cross-play (controls): ' + problems.join('; '));
console.log(`voice cross-play (controls): after the media worker died, the app showed the new code “${web.afterKill}” ` +
	`${appBack.toFixed(1)} s later and Firefox heard it again after ${back.toFixed(1)} s; each control did to Firefox what it does on the site`);
EOF2
	exit 0
fi

# The app showed the code all four shared, then the one the three left shared.
node - "$work/results.json" "$logs/voice-crossplay-app.log" <<'EOF'
const fs = require('node:fs');
const fail = (message) => { console.error(message); process.exit(1); };
const web = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const line = fs.readFileSync(process.argv[3], 'utf8').split(/\r?\n/).find((l) => l.startsWith('VOICE-CODES '));
const app = JSON.parse(line.slice('VOICE-CODES '.length));
for (const key of ['withApp', 'afterLeave']) {
	if (!app.includes(web[key])) fail(`the app never showed the code the browsers shared (${key}): ${web[key]}; the app: ${JSON.stringify(app)}`);
}
if (app.indexOf(web.withApp) > app.indexOf(web.afterLeave)) fail(`the app showed the codes out of order: ${JSON.stringify(app)}`);
if (new Set([web.before, web.withApp, web.afterLeave, web.afterApp]).size !== 4) fail(`a code stayed the same as the group changed: ${JSON.stringify(web)}`);
for (const one of web.tap ?? []) {
	console.log(`listener: producer ${one.producer.slice(0, 8)}, ${one.packets} packets, senders ${JSON.stringify(one.senders)}, ` +
		`${one.unsealed} unsealed, decoded ${JSON.stringify(one.decoded)}`);
}
console.log(`voice cross-play: the app (seat ${web.appSeat}) shared “${web.withApp}” with Chromium, ` +
	`Firefox and WebKit, then “${web.afterLeave}” once WebKit left; Firefox heard the app speak; ` +
	`after the app left, “${web.afterApp}”`);
EOF
