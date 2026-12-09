#!/usr/bin/env bash
# Checks the app the release build made and puts what the publish job signs
# in <out> (MCR-251, MCR-9): Agent-MCR_<version>_universal.app.tar and SHA256SUMS.
#
#   check-bundle.sh <tauri bundle folder> <version> <out folder>
#
# The app must be ad-hoc signed (the build holds no certificate: sign-macos.sh
# signs it in the publish job), universal (arm64 and x86_64, nothing else) and declare macOS 26 as its minimum
# (bundle.macOS.minimumSystemVersion, the cask's depends_on).
set -euo pipefail

if [ $# -ne 3 ]; then
  echo "usage: $0 <bundle folder> <version> <out folder>" >&2
  exit 2
fi
bundle=$1 version=$2 out=$3
app="$bundle/macos/Agent MCR.app"
fail() {
  echo "::error::$1"
  exit 1
}

codesign --verify --deep --strict "$app"
# The whole answer first: `codesign -dv … | grep -q` stops reading at the
# match, codesign dies of SIGPIPE on its next line, and pipefail fails the
# step (review 17714 P3-1: 14 failures in 300 runs)
signature=$(codesign -dv "$app" 2>&1)
grep -qx 'Signature=adhoc' <<<"$signature" || fail "The app is not ad-hoc signed"

archs=$(lipo -archs "$app/Contents/MacOS/agent-mcr")
[ "$(tr ' ' '\n' <<<"$archs" | sort | tr '\n' ' ')" = "arm64 x86_64 " ] || fail "The binary is built for '$archs', not arm64 and x86_64"

minimum=$(plutil -extract LSMinimumSystemVersion raw -o - "$app/Contents/Info.plist")
[ "$minimum" = 26.0 ] || fail "The app declares macOS $minimum as its minimum, not 26.0"

# A tar, because the artifact's zip keeps no permissions; without extended
# attributes, which a signature does not allow in a bundle
mkdir -p "$out"
COPYFILE_DISABLE=1 tar -cf "$out/Agent-MCR_${version}_universal.app.tar" --no-xattrs --no-mac-metadata -C "$bundle/macos" "Agent MCR.app"
(cd "$out" && shasum -a 256 -- "Agent-MCR_${version}_universal.app.tar" > SHA256SUMS && cat SHA256SUMS)
