#!/usr/bin/env bash
# A release build of the iPhone app (P5D.15, docs/ios.md): archived, signed with the
# owner's team and exported for App Store Connect, from the command line, then checked.
#
#   ios/release.sh             archive and export to ios/DerivedData/release/export
#   ios/release.sh upload      the same, then upload the .ipa to App Store Connect (P5D.16)
#
# RIVERMIND_TEAM   the team id (D9QMP3LP8H, the owner's: D-20). The project names no team,
#                  so CI and the Simulator need none.
# RIVERMIND_ASC_KEY_ID, RIVERMIND_ASC_ISSUER
#                  the owner's App Store Connect API key, for the upload alone; altool finds its
#                  .p8 in ~/.appstoreconnect/private_keys (CONTRIBUTING.md).
#
# Signing is manual and never touches Xcode's accounts: the archive and the export use the
# Apple Distribution certificate in the login keychain and the App Store profile
# “RiverMind Poker App Store Apple Sign-In” (V6L2YR9HT3, 2026-12-09; each earlier one went
# invalid when the app ID gained a capability: Push Notifications, P11.5, then Sign in with
# Apple, D-42), both made through the App Store Connect API with the key
# (owner, 2026-11-29: “The key only”), and the upload is altool's with the key. Never pass
# -allowProvisioningUpdates or an -authentication* flag to xcodebuild: with them it loaded the
# Apple ID signed in to Xcode, found its keychain entry invalid and signed the owner out of
# Xcode, every time, with the API key passed too (2026-11-29). Around each xcodebuild the
# script compares Xcode's signed-in accounts and stops if one went.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
what=${1:-export}
case "$what" in export | upload) ;; *) echo "usage: ios/release.sh [export|upload]" >&2; exit 2 ;; esac

out="$here/DerivedData/release"
archive="$out/RiverMind.xcarchive"
exported="$out/export"
logs="$out/logs"

team=${RIVERMIND_TEAM:-D9QMP3LP8H}
profile="RiverMind Poker App Store Apple Sign-In"
live_activity_profile="RiverMind Poker Live Activity App Store"
identity="Apple Distribution"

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

# The certificate and the profile must be here already; nothing makes them on the fly.
security find-identity -v -p codesigning | grep -q "Apple Distribution: .*($team)" || {
	echo "No Apple Distribution identity for team $team in the keychain (BUILD.md, P5D.16)" >&2
	exit 1
}
profiles_dir="$HOME/Library/MobileDevice/Provisioning Profiles"
require_profile() {
	local wanted=$1
	local found=
	for candidate in "$profiles_dir"/*.mobileprovision; do
		[ -f "$candidate" ] || continue
		if security cms -D -i "$candidate" 2>/dev/null | plutil -extract Name raw -o - - 2>/dev/null | grep -qx "$wanted"; then
			found=$candidate
		fi
	done
	[ -n "$found" ] || { echo "No provisioning profile named “$wanted” in $profiles_dir" >&2; exit 1; }
}
require_profile "$profile"
require_profile "$live_activity_profile"
if [ "$what" = upload ] && { [ -z "${RIVERMIND_ASC_KEY_ID:-}" ] || [ -z "${RIVERMIND_ASC_ISSUER:-}" ]; }; then
	echo "The upload needs RIVERMIND_ASC_KEY_ID and RIVERMIND_ASC_ISSUER (CONTRIBUTING.md)" >&2
	exit 1
fi

# Xcode's signed-in accounts, as its defaults list them. An xcodebuild that drops one has
# signed the owner out: stop there, and sign nothing more from the command line. An empty
# list before is no reason to stop (the owner may be signed out already).
accounts() { defaults read com.apple.dt.Xcode DVTDeveloperAccountManagerAppleIDLists 2>/dev/null | grep -c 'identifier' || true; }
before=$(accounts)
check_accounts() {
	if [ "$(accounts)" -lt "$before" ]; then
		echo "Xcode's signed-in accounts went from $before to $(accounts) during $1: stop command-line signing and tell the owner" >&2
		exit 1
	fi
}

rm -rf "$out"
mkdir -p "$logs"

# Table voice is native (P8.2): the media (WebRTC M140, libmediasoupclient) and the MLS
# member, built for an iPhone.
echo "Building the voice frameworks"
"$here/voice/frameworks.sh" "$logs/voice-frameworks.log"

echo "Archiving build $build for team $team"
xcodebuild archive \
	-project "$here/RiverMind.xcodeproj" \
	-scheme RiverMind \
	-configuration Release \
	-destination 'generic/platform=iOS' \
	-archivePath "$archive" \
	DEVELOPMENT_TEAM="$team" \
	CODE_SIGN_STYLE=Manual \
	CODE_SIGN_IDENTITY="$identity" \
	RIVERMIND_APP_PROFILE="$profile" \
	RIVERMIND_LIVE_ACTIVITY_PROFILE="$live_activity_profile" \
	>"$logs/archive.log" 2>&1 || { check_accounts archive; tail -40 "$logs/archive.log" >&2; exit 1; }
check_accounts archive

# Export to an .ipa, so the checks below read the app as it is uploaded.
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
	<string>manual</string>
	<key>signingCertificate</key>
	<string>$identity</string>
	<key>provisioningProfiles</key>
	<dict>
		<key>com.rivermindpoker.app</key>
		<string>$profile</string>
		<key>com.rivermindpoker.app.live-activity</key>
		<string>$live_activity_profile</string>
	</dict>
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
		>"$logs/$1.log" 2>&1 || {
		check_accounts "$1"
		grep -E 'error:' "$logs/$1.log" >&2 || tail -40 "$logs/$1.log" >&2
		exit 1
	}
	check_accounts "$1"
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
# WebRTC.framework carries a camera capturer the app never starts: App Store Connect refuses
# a build without the camera's purpose string (ITMS-90683, build 15).
[ -n "$(read_plist NSCameraUsageDescription)" ] || fail "no camera usage description (WebRTC references the camera)"
# Only a debug build may speak plain HTTP to a local server (AGENTS.md).
[ -z "$(read_plist NSAppTransportSecurity)" ] || fail "the release allows plain HTTP"
# Export compliance is answered in the Info.plist (P5D.16, docs/ios.md).
[ "$(read_plist ITSAppUsesNonExemptEncryption)" = false ] || fail "ITSAppUsesNonExemptEncryption is not false"
[ -d "$app/Frameworks/WebRTC.framework" ] || fail "WebRTC.framework is missing"
[ -f "$app/third-party-notices.txt" ] || fail "the third-party notices are missing"
cmp -s "$app/third-party-notices.txt" "$root/licenses/native-voice.txt" || fail "the app's notices are not licenses/native-voice.txt"
[ "$(read_plist UIBackgroundModes)" != "" ] || fail "no background mode for voice"
[ "$(read_plist NSSupportsLiveActivities)" = true ] || fail "NSSupportsLiveActivities is not true"
ext="$app/PlugIns/RiverMindLiveActivity.appex"
[ -d "$ext" ] || fail "RiverMindLiveActivity.appex is missing"
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$ext/Info.plist" 2>/dev/null || true)" = com.rivermindpoker.app.live-activity ] || fail "Live Activity extension bundle id mismatch"
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$ext/Info.plist" 2>/dev/null || true)" = "$build" ] || fail "Live Activity extension CFBundleVersion mismatch"
if strings "$app/RiverMind" | grep -q 'RIVERMIND_VOICE_TONE'; then fail "a debug-only switch is in the binary"; fi
codesign --verify --deep --strict "$app" || fail "the signature does not verify"
authority=$(codesign -dvv "$app" 2>&1 | sed -n 's/^Authority=\(Apple Distribution.*\)/\1/p' | head -1)
[ -n "$authority" ] || fail "not signed for distribution: $(codesign -dvv "$app" 2>&1 | grep Authority | head -1)"
codesign -d --entitlements - --xml "$app" 2>/dev/null | plutil -p - >"$out/entitlements.txt" || true
grep -q '"get-task-allow" => false' "$out/entitlements.txt" || fail "the build can be debugged (get-task-allow)"
# Invite links open the app (P5D.8a).
grep -q 'applinks:rivermindpoker.com' "$out/entitlements.txt" || fail "no Associated Domains entitlement for the site"
grep -q 'com.apple.developer.applesignin' "$out/entitlements.txt" || fail "no Sign in with Apple entitlement (D-42)"
grep -q '"aps-environment" => "production"' "$out/entitlements.txt" || fail "no production push entitlement (aps-environment)"
size=$(du -h "$ipa" | cut -f1)
echo "RiverMind Poker $version ($build), signed by $authority: $ipa ($size)"
if [ "$what" = upload ]; then
	# altool with the API key: no xcodebuild, so nothing loads Xcode's accounts.
	echo "Uploading to App Store Connect"
	xcrun altool --upload-app --type ios --file "$ipa" \
		--apiKey "$RIVERMIND_ASC_KEY_ID" --apiIssuer "$RIVERMIND_ASC_ISSUER" \
		>"$logs/upload.log" 2>&1 || { check_accounts upload; tail -40 "$logs/upload.log" >&2; exit 1; }
	check_accounts upload
	echo "RiverMind Poker $version ($build): uploaded to App Store Connect"
fi
