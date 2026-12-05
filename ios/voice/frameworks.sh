#!/usr/bin/env bash
# The frameworks the app's native voice links (P8.2): the media (WebRTC M140 with
# libmediasoupclient and the bridge, voice/build-apple.sh) and the MLS member
# (mls/build-apple.sh), into ios/voice/swift/Frameworks and ios/mls/swift/Frameworks
# (both ignored by Git). Each build is incremental, so this is quick once they are
# made; every script that builds the app runs it first. Its log goes to the file it
# is given, or to standard error.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
log=${1:-/dev/stderr}
"$here/build-apple.sh" >>"$log" 2>&1 || { echo "ios/voice/build-apple.sh failed (see $log)" >&2; exit 1; }
"$here/../mls/build-apple.sh" >>"$log" 2>&1 || { echo "ios/mls/build-apple.sh failed (see $log)" >&2; exit 1; }
