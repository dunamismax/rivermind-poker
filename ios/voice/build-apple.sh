#!/usr/bin/env bash
# Builds the app's native voice media (P8.2): WebRTC M140 with libmediasoupclient
# and the SFrame frame hooks of bridge/, as two XCFrameworks in swift/Frameworks/
# (ignored by Git) for an iPhone and the iOS Simulator:
#
#   WebRTC.xcframework          the prebuilt WebRTC M140 (branch-heads/7339) of
#                               mediasoup-client-swift 0.13.2, checked by SHA-256
#   RiverMindMedia.xcframework  libsdptransform, libmediasoupclient (VLprojects'
#                               fork, vl-3.5.0.1) and bridge/, static, built here
#                               against that WebRTC's own source headers
#
# Every source is pinned to a commit and every download to a checksum. What is
# fetched is kept in .deps/ (ignored), so a second run builds without the network.
# No WebRTC is compiled: WebRTC.framework exports its C++ API (it was built with
# rtc_enable_symbol_export, use_rtti and the system libc++), so code compiled
# against the same revision's headers links to it.
#
#   ios/voice/build-apple.sh            # fetch what is missing, then build
#   NICE=19 ios/voice/build-apple.sh    # at a lower priority (a loaded Mac)
set -euo pipefail
cd "$(dirname "$0")"
here=$(pwd)

# --- Pins -------------------------------------------------------------------
MCS_VERSION=0.13.2
MCS_COMMIT=a3206f704fb2f13390c74df45dba692a1c8a5598
WEBRTC_ZIP_SHA256=b66dd3270a25b93ee3d5804822a012387b493e62267af5c398d88732f7bcd6ff
WEBRTC_COMMIT=36ea4535a500ac137dbf1f577ce40dc1aaa774ef        # refs/branch-heads/7339 (M140)
CHROMIUM_THIRD_PARTY_COMMIT=e30091e8987ee0bb0cd30bc467250a96a7614762  # src/third_party in that DEPS
LMSC_COMMIT=b5bf745a2e89e062957b7bc39043d2f3f2f8ef86          # VLprojects/libmediasoupclient vl-3.5.0.1
SDPTRANSFORM_COMMIT=f0588dd74adca46fd4c9bbfa1b31da426fac1085  # VLprojects/libsdptransform, as its CMake pins
DEPLOYMENT=26.0

deps=.deps
frameworks=swift/Frameworks
mkdir -p "$deps" "$frameworks"

fetch_commit() { # dir url commit [sparse paths...]
	local dir=$1 url=$2 commit=$3; shift 3
	if [ -d "$dir/.git" ] && [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" = "$commit" ]; then return; fi
	rm -rf "$dir"; git init -q "$dir"
	if [ $# -gt 0 ]; then
		git -C "$dir" sparse-checkout set --no-cone "$@"
		git -C "$dir" fetch -q --depth 1 --filter=blob:none "$url" "$commit"
	else
		git -C "$dir" fetch -q --depth 1 "$url" "$commit"
	fi
	git -C "$dir" -c advice.detachedHead=false checkout -q FETCH_HEAD
	[ "$(git -C "$dir" rev-parse HEAD)" = "$commit" ] || { echo "fetched the wrong commit for $url" >&2; exit 1; }
}

# --- WebRTC.xcframework -----------------------------------------------------
zip="$deps/WebRTC-$MCS_VERSION.xcframework.zip"
if [ ! -f "$zip" ]; then
	curl -fsSL -o "$zip.part" \
		"https://github.com/VLprojects/mediasoup-client-swift/releases/download/$MCS_VERSION/WebRTC.xcframework.zip"
	mv "$zip.part" "$zip"
fi
echo "$WEBRTC_ZIP_SHA256  $zip" | shasum -a 256 -c - >/dev/null || { echo "WebRTC.xcframework.zip: checksum mismatch" >&2; exit 1; }
if [ ! -f "$frameworks/WebRTC.xcframework/.sha256" ] || [ "$(cat "$frameworks/WebRTC.xcframework/.sha256")" != "$WEBRTC_ZIP_SHA256" ]; then
	rm -rf "$frameworks/WebRTC.xcframework"
	unzip -q -o "$zip" -d "$frameworks"
	echo "$WEBRTC_ZIP_SHA256" > "$frameworks/WebRTC.xcframework/.sha256"
fi

# --- Sources ----------------------------------------------------------------
fetch_commit "$deps/mediasoup-client-swift" https://github.com/VLprojects/mediasoup-client-swift.git "$MCS_COMMIT"
fetch_commit "$deps/libmediasoupclient" https://github.com/VLprojects/libmediasoupclient.git "$LMSC_COMMIT"
fetch_commit "$deps/libsdptransform" https://github.com/VLprojects/libsdptransform.git "$SDPTRANSFORM_COMMIT"
fetch_commit "$deps/third_party" https://chromium.googlesource.com/chromium/src/third_party "$CHROMIUM_THIRD_PARTY_COMMIT" /abseil-cpp/
if [ ! -f "$deps/webrtc/.patched" ] || [ "$(git -C "$deps/webrtc" rev-parse HEAD 2>/dev/null)" != "$WEBRTC_COMMIT" ]; then
	fetch_commit "$deps/webrtc" https://webrtc.googlesource.com/src "$WEBRTC_COMMIT"
	# The header patches WebRTC.framework was built with (mediasoup-client-swift's
	# build.sh), so the declarations compiled here are the ones it exports.
	for patch in "$deps"/mediasoup-client-swift/patches/*.patch; do
		patch -s -p0 -d "$deps/webrtc" < "$patch"
	done
	mkdir -p "$deps/webrtc/third_party"
	ln -sfn "$here/$deps/third_party/abseil-cpp" "$deps/webrtc/third_party/abseil-cpp"
	touch "$deps/webrtc/.patched"
fi

# --- Compile ----------------------------------------------------------------
webrtc="$here/$deps/webrtc"
lmsc="$here/$deps/libmediasoupclient"
sdpt="$here/$deps/libsdptransform"
build="$deps/build"
nice=${NICE:-0}

# NDEBUG as WebRTC's release build had it: RTC_DCHECK_IS_ON changes the layout
# of some of its classes. -fvisibility=hidden keeps these libraries' own C++
# from clashing with anything else in the app.
common=(
	-std=c++20 -O2 -fPIC -fvisibility=hidden -fvisibility-inlines-hidden -fobjc-arc
	-DNDEBUG -DWEBRTC_POSIX -DWEBRTC_MAC -DWEBRTC_IOS
	-I"$lmsc/include" -I"$sdpt/include"
	-I"$webrtc" -I"$webrtc/third_party/abseil-cpp"
	-I"$webrtc/sdk/objc" -I"$webrtc/sdk/objc/base" -I"$webrtc/sdk/objc/api"
	-I"$here/bridge/include"
	-Wno-deprecated-declarations -Wno-deprecated-literal-operator -Wno-shorten-64-to-32 -Wno-nullability-completeness
)

sources=(
	"$sdpt/src/grammar.cpp" "$sdpt/src/parser.cpp" "$sdpt/src/writer.cpp"
)
for f in Consumer DataConsumer DataProducer Device Handler Logger PeerConnection Producer \
	Transport mediasoupclient ortc scalabilityMode sdp/MediaSection sdp/RemoteSdp sdp/Utils; do
	sources+=("$lmsc/src/$f.cpp")
done
for f in bridge/*.mm; do sources+=("$here/$f"); done

# libmediasoupclient's version header, which its CMake would write.
sed -e 's/@mediasoupclient_VERSION_MAJOR@/3/' -e 's/@mediasoupclient_VERSION_MINOR@/5/' \
	-e 's/@mediasoupclient_VERSION_PATCH@/0/' "$lmsc/version.hpp.in" > "$lmsc/include/version.hpp"

# An object is made again when any of the bridge's headers is newer than it.
newest_header=$(ls -t bridge/include/*.h bridge/*.h | head -1)

compile_platform() { # sdk target
	local sdk=$1 target=$2 out="$build/$1"
	local sysroot; sysroot=$(xcrun --sdk "$sdk" --show-sdk-path)
	mkdir -p "$out/obj"
	local objects=() pids=() jobs=${JOBS:-4}
	for src in "${sources[@]}"; do
		local obj="$out/obj/$(echo "$src" | sed -e "s|$here/||" -e 's|[/.]|_|g').o"
		objects+=("$obj")
		if [ "$obj" -nt "$src" ] && [ "$obj" -nt "$0" ] && [ "$obj" -nt "$newest_header" ]; then continue; fi
		local lang=c++; [[ $src == *.mm ]] && lang=objective-c++
		nice -n "$nice" xcrun --sdk "$sdk" clang++ -x "$lang" -target "$target" -isysroot "$sysroot" \
			"${common[@]}" -c "$src" -o "$obj" &
		pids+=($!)
		if [ ${#pids[@]} -ge "$jobs" ]; then wait "${pids[0]}"; pids=("${pids[@]:1}"); fi
	done
	for pid in ${pids[@]+"${pids[@]}"}; do wait "$pid"; done
	rm -f "$out/libRiverMindMedia.a"
	xcrun --sdk "$sdk" libtool -static -o "$out/libRiverMindMedia.a" "${objects[@]}" 2>/dev/null
}

compile_platform iphoneos "arm64-apple-ios$DEPLOYMENT"
compile_platform iphonesimulator "arm64-apple-ios$DEPLOYMENT-simulator"

# The headers in a folder named after their module: a target that also links
# another static XCFramework (RiverMindMLS, for RiverMindVoice) would otherwise
# get two module.modulemap files at the top of one include directory.
headers="$build/headers"
rm -rf "$headers"
mkdir -p "$headers/RiverMindMediaCore"
cp bridge/include/* "$headers/RiverMindMediaCore/"
out="$frameworks/RiverMindMedia.xcframework"
rm -rf "$out"
xcodebuild -create-xcframework \
	-library "$build/iphoneos/libRiverMindMedia.a" -headers "$headers" \
	-library "$build/iphonesimulator/libRiverMindMedia.a" -headers "$headers" \
	-output "$out" >/dev/null
for sdk in iphoneos iphonesimulator; do
	printf '%-16s %s bytes\n' "$sdk" "$(stat -f %z "$build/$sdk/libRiverMindMedia.a")"
done
echo "wrote ios/voice/$out and ios/voice/$frameworks/WebRTC.xcframework"
