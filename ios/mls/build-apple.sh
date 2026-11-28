#!/usr/bin/env bash
# Builds the app's MLS member (P5D.9) as an XCFramework of static libraries for
# an iPhone, the iOS Simulator and this Mac: swift/Frameworks/RiverMindMLS.xcframework,
# which the Swift package in swift/ links. Adds Rust's iOS targets if missing.
#
#   ios/mls/build-apple.sh
set -euo pipefail
cd "$(dirname "$0")"

targets=(aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin)
rustup target add "${targets[@]}" >/dev/null
for target in "${targets[@]}"; do
	IPHONEOS_DEPLOYMENT_TARGET=26.0 MACOSX_DEPLOYMENT_TARGET=26.0 \
		cargo build --release --locked --lib --target "$target"
done

out=swift/Frameworks/RiverMindMLS.xcframework
rm -rf "$out"; mkdir -p "$(dirname "$out")"
args=()
for target in "${targets[@]}"; do
	args+=(-library "target/$target/release/librivermind_mls.a" -headers include)
done
xcodebuild -create-xcframework "${args[@]}" -output "$out" >/dev/null
for target in "${targets[@]}"; do
	printf '%-22s %s bytes\n' "$target" "$(stat -f %z "target/$target/release/librivermind_mls.a")"
done
echo "wrote ios/mls/$out"
