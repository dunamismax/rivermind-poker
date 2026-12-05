#!/usr/bin/env bash
# The third-party notices of the code WebRTC.framework builds in (P8.2), from the same
# revisions as the pinned WebRTC M140 (branch-heads/7339 and its DEPS), printed to
# standard out for licenses/native-voice.txt. Each comes from googlesource's own copy
# of the file at the commit named beside it.
#
#   ios/voice/notices.sh > /tmp/notices.txt
set -euo pipefail

third_party=e30091e8987ee0bb0cd30bc467250a96a7614762  # chromium/src/third_party in WebRTC's DEPS
chromium=https://chromium.googlesource.com
# name | repository | commit | file
sources=(
	"Abseil|$chromium/chromium/src/third_party|$third_party|abseil-cpp/LICENSE"
	"BoringSSL|https://boringssl.googlesource.com/boringssl|ddb2ca4b48fca9a1c468d83dc513b837331843ac|LICENSE"
	"crc32c|$chromium/external/github.com/google/crc32c|d3d60ac6e0f16780bcfcc825385e1d338801a558|LICENSE"
	"dav1d|$chromium/external/github.com/videolan/dav1d|716164239ad6e6b11c5dcdaa3fb540309d499833|COPYING"
	"libaom|https://aomedia.googlesource.com/aom|e91b7aa26d6d0979bba2bee5e1c27a7a695e0226|LICENSE"
	"libaom (patents)|https://aomedia.googlesource.com/aom|e91b7aa26d6d0979bba2bee5e1c27a7a695e0226|PATENTS"
	"libsrtp|$chromium/chromium/deps/libsrtp|a52756acb1c5e133089c798736dd171567df11f5|LICENSE"
	"libvpx|$chromium/webm/libvpx|a985e5e847a2fe69bef3e547cf25088132194e39|LICENSE"
	"libvpx (patents)|$chromium/webm/libvpx|a985e5e847a2fe69bef3e547cf25088132194e39|PATENTS"
	"libyuv|$chromium/libyuv/libyuv|cdd3bae84818e78466fec1ce954eead8f403d10c|LICENSE"
	"Opus|$chromium/chromium/src/third_party|$third_party|opus/src/COPYING"
	"PFFFT|$chromium/chromium/src/third_party|$third_party|pffft/LICENSE"
	"RNNoise|$chromium/chromium/src/third_party|$third_party|rnnoise/COPYING"
)
rule=================================================================================
for source in "${sources[@]}"; do
	IFS='|' read -r name repository commit file <<<"$source"
	echo "$rule"
	echo "$name ($repository, $commit, $file)"
	echo "$rule"
	echo
	curl -fsSL "$repository/+/$commit/$file?format=TEXT" | base64 --decode
	echo
done
