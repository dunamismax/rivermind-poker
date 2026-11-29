#!/usr/bin/env bash
# A release build of the iPhone app (P5D.15, docs/ios.md): archived, signed with the
# owner's team and exported for App Store Connect, from the command line, then checked.
#
#   ios/release.sh             archive and export to ios/DerivedData/release/export
#   ios/release.sh upload      the same, then upload the build to App Store Connect (P5D.16)
#
# RIVERMIND_TEAM   the team id; by default the paid team of the account signed in to Xcode
#                  (D-23). The project names no team, so CI and the Simulator need none.
# RIVERMIND_ASC_KEY_ID, RIVERMIND_ASC_ISSUER, RIVERMIND_ASC_KEY
#                  an App Store Connect API key (its id, its issuer and the path of its .p8),
#                  used instead of the account signed in to Xcode when all three are set:
#                  command-line xcodebuild cannot always read that account's credentials.
#
# Signing is automatic: xcodebuild's -allowProvisioningUpdates lets Xcode make the App ID,
# the distribution certificate and the profiles with the signed-in account. If Apple asks
# for the account's password or a code, the owner enters it (D-23).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
what=${1:-export}
case "$what" in export | upload) ;; *) echo "usage: ios/release.sh [export|upload]" >&2; exit 2 ;; esac

out="$here/DerivedData/release"
archive="$out/RiverMind.xcarchive"
exported="$out/export"
logs="$out/logs"

team=${RIVERMIND_TEAM:-}
if [ -z "$team" ]; then
	# Xcode keeps each signed-in account's teams in its defaults; take the one paid team.
	team=$(defaults read com.apple.dt.Xcode IDEProvisioningTeamByIdentifier 2>/dev/null |
		awk '/isFreeProvisioningTeam = 0/ { paid = 1 } /teamID = / { if (paid) { gsub(/[ ;"]/, "", $3); print $3; exit } }')
fi
if [ -z "$team" ]; then
	echo "No paid team found in Xcode's accounts: sign in to Xcode, or set RIVERMIND_TEAM" >&2
	exit 1
fi

# The same version checks as ios/test.sh: the build the app names to the server is its
# CFBundleVersion.
build=$(sed -n 's/.*public static let number = \([0-9][0-9]*\).*/\1/p' "$here/RiverMindKit/Sources/RiverMindKit/AppBuild.swift")
for version in $(sed -n 's/.*CURRENT_PROJECT_VERSION = \([^;]*\);.*/\1/p' "$here/RiverMind.xcodeproj/project.pbxproj"); do
	if [ "$version" != "$build" ]; then
		echo "CURRENT_PROJECT_VERSION is $version but AppBuild.number is $build: make them agree" >&2
		exit 1
	fi
done
if [ ! -f "$root/web/src/lib/server/api/app-sessions/build-$build.json" ]; then
	echo "build $build has no recorded session (web/src/lib/server/api/app-sessions): record one first" >&2
	exit 1
fi

# How xcodebuild reaches the developer account to make profiles and upload.
auth=(-allowProvisioningUpdates)
if [ -n "${RIVERMIND_ASC_KEY_ID:-}" ] && [ -n "${RIVERMIND_ASC_ISSUER:-}" ] && [ -n "${RIVERMIND_ASC_KEY:-}" ]; then
	auth+=(-authenticationKeyID "$RIVERMIND_ASC_KEY_ID" -authenticationKeyIssuerID "$RIVERMIND_ASC_ISSUER" -authenticationKeyPath "$RIVERMIND_ASC_KEY")
fi

rm -rf "$out"
mkdir -p "$logs"

# Table voice runs the site's voice code from the app's own files (P5D.10).
echo "Building the voice page"
(cd "$root/web" && pnpm voice:bundle >"$logs/voice-bundle.log" 2>&1) || { cat "$logs/voice-bundle.log" >&2; exit 1; }

echo "Archiving build $build for team $team"
xcodebuild archive \
	-project "$here/RiverMind.xcodeproj" \
	-scheme RiverMind \
	-configuration Release \
	-destination 'generic/platform=iOS' \
	-archivePath "$archive" \
	"${auth[@]}" \
	DEVELOPMENT_TEAM="$team" \
	CODE_SIGN_STYLE=Automatic \
	>"$logs/archive.log" 2>&1 || { tail -40 "$logs/archive.log" >&2; exit 1; }

# Export to an .ipa first, always, so the checks below read the distribution-signed app
# itself (the archive's copy carries only a development signature); `upload` then sends
# the same archive to App Store Connect.
write_options() {
	cat >"$out/ExportOptions-$1.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key>
	<string>app-store-connect</string>
	<key>destination</key>
	<string>$1</string>
	<key>teamID</key>
	<string>$team</string>
	<key>signingStyle</key>
	<string>automatic</string>
	<key>uploadSymbols</key>
	<true/>
	<key>manageAppVersionAndBuildNumber</key>
	<false/>
</dict>
</plist>
PLIST
}
export_as() {
	write_options "$1"
	echo "Exporting for App Store Connect ($1)"
	xcodebuild -exportArchive \
		-archivePath "$archive" \
		-exportPath "$exported${2:-}" \
		-exportOptionsPlist "$out/ExportOptions-$1.plist" \
		"${auth[@]}" \
		>"$logs/$1.log" 2>&1 || {
		grep -E 'error:|Failed to load credentials' "$logs/$1.log" >&2 || tail -40 "$logs/$1.log" >&2
		echo "The $1 needs the developer account: sign in again in Xcode (Settings, Accounts), or set the RIVERMIND_ASC_* key (docs/ios.md)" >&2
		exit 1
	}
}
export_as export

# What a release must be, read from the exported .ipa's app.
ipa=$(ls "$exported"/*.ipa 2>/dev/null | head -1)
[ -n "$ipa" ] || { echo "release check failed: no .ipa exported" >&2; exit 1; }
rm -rf "$out/ipa"
mkdir -p "$out/ipa"
unzip -q "$ipa" -d "$out/ipa"
app="$out/ipa/Payload/RiverMind.app"
plist="$app/Info.plist"
fail() { echo "release check failed: $1" >&2; exit 1; }
read_plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$plist" 2>/dev/null || true; }

[ "$(read_plist CFBundleIdentifier)" = com.rivermindpoker.app ] || fail "bundle id is $(read_plist CFBundleIdentifier)"
[ "$(read_plist CFBundleVersion)" = "$build" ] || fail "CFBundleVersion is $(read_plist CFBundleVersion), not $build"
version=$(read_plist CFBundleShortVersionString)
[ -n "$(read_plist NSMicrophoneUsageDescription)" ] || fail "no microphone usage description"
# Only a debug build may speak plain HTTP to a local server (AGENTS.md).
[ -z "$(read_plist NSAppTransportSecurity)" ] || fail "the release allows plain HTTP"
[ -d "$app/Voice.bundle" ] || fail "Voice.bundle is missing"
[ -f "$app/Voice.bundle/index.html" ] || fail "Voice.bundle has no page"
if strings "$app/RiverMind" | grep -q 'RIVERMIND_VOICE_TONE'; then fail "a debug-only switch is in the binary"; fi
codesign --verify --deep --strict "$app" || fail "the signature does not verify"
authority=$(codesign -dvv "$app" 2>&1 | sed -n 's/^Authority=\(Apple Distribution.*\)/\1/p' | head -1)
[ -n "$authority" ] || fail "not signed for distribution: $(codesign -dvv "$app" 2>&1 | grep Authority | head -1)"
codesign -d --entitlements - --xml "$app" 2>/dev/null | plutil -p - >"$out/entitlements.txt" || true
grep -q '"get-task-allow" => false' "$out/entitlements.txt" || fail "the build can be debugged (get-task-allow)"
# Invite links open the app (P5D.8a).
grep -q 'applinks:rivermindpoker.com' "$out/entitlements.txt" || fail "no Associated Domains entitlement for the site"
size=$(du -h "$ipa" | cut -f1)
echo "RiverMind Poker $version ($build), signed by $authority: $ipa ($size)"
if [ "$what" = upload ]; then
	export_as upload -upload
	echo "RiverMind Poker $version ($build): uploaded to App Store Connect"
fi
