#!/usr/bin/env bash
# Signs the app the release build made with the Developer ID certificate and
# the hardened runtime, has Apple notarize it, and makes the disk image that
# is published (MCR-9): <out>/Agent-MCR_<version>_universal.dmg and SHA256SUMS.
#
#   sign-macos.sh <Agent MCR.app> <version> <out folder>
#
#   SIGN_IDENTITY   the identity "Developer ID Application: <name> (<team>)"
#   SIGN_KEYCHAIN   the keychain that holds it (optional: the search list)
# and what notarytool signs in with, either
#   NOTARY_PROFILE  a profile `xcrun notarytool store-credentials` stored
# or an App Store Connect API key:
#   NOTARY_KEY      the path of its .p8 file
#   NOTARY_KEY_ID   its key ID
#   NOTARY_ISSUER   the issuer ID
#
# The release workflow's publish job runs it; with the certificate in the
# login keychain and a stored profile it runs on the owner's Mac the same way.
# The app it is given is not changed: it works on a copy.
#
# No entitlements: the app is one binary, and the ad-hoc builds 0.2.0 to 0.2.2
# already ran under the hardened runtime without any (`flags=0x10002(adhoc,runtime)`).
#
# The app is notarized and stapled first, then put in the disk image, which is
# signed, notarized and stapled too: so both open on a Mac that is offline.
set -euo pipefail

if [ $# -ne 3 ]; then
  echo "usage: $0 <Agent MCR.app> <version> <out folder>" >&2
  exit 2
fi
app=$1 version=$2 out=$3
fail() {
  echo "::error::$1"
  exit 1
}

[ -n "${SIGN_IDENTITY:-}" ] || fail "SIGN_IDENTITY is not set"
[[ $SIGN_IDENTITY == "Developer ID Application: "* ]] || fail "SIGN_IDENTITY is not a Developer ID Application identity"
if [ -n "${NOTARY_PROFILE:-}" ]; then
  notary=(--keychain-profile "$NOTARY_PROFILE")
elif [ -n "${NOTARY_KEY:-}" ] && [ -n "${NOTARY_KEY_ID:-}" ] && [ -n "${NOTARY_ISSUER:-}" ]; then
  [ -f "$NOTARY_KEY" ] || fail "NOTARY_KEY names no file"
  notary=(--key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER")
else
  fail "Set NOTARY_PROFILE, or NOTARY_KEY, NOTARY_KEY_ID and NOTARY_ISSUER"
fi
# Expanded as ${keychain[@]+…}: macOS's bash 3.2 calls an empty array unset
keychain=()
if [ -n "${SIGN_KEYCHAIN:-}" ]; then
  keychain=(--keychain "$SIGN_KEYCHAIN")
fi

[ -d "$app" ] || fail "$app is not an app"
said=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
[ "$said" = "$version" ] || fail "The app says version $said, not $version"
# One codesign call signs the bundle and its one binary. Other code in the
# bundle (a helper, a framework) would need its own signature first.
[ "$(find "$app/Contents/MacOS" -mindepth 1 | wc -l | tr -d ' ')" = 1 ] || fail "Contents/MacOS holds more than the one binary this script signs"
for nested in Frameworks PlugIns Helpers XPCServices Library; do
  [ ! -e "$app/Contents/$nested" ] || fail "Contents/$nested holds code this script does not sign"
done
# And nowhere else either, such as a helper among the resources: the main
# executable is the only Mach-O file of the bundle (review 17981, 6)
main="$app/Contents/MacOS/$(plutil -extract CFBundleExecutable raw -o - "$app/Contents/Info.plist")"
[ -f "$main" ] || fail "The app has no main executable"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The list first and each answer on its own, so a find or a file that fails
# stops the script instead of passing for "no other code" (review 17984)
find "$app" -type f -print0 > "$work/files" || fail "The app's files could not be listed"
while IFS= read -r -d '' item; do
  kind=$(file -bE "$item") || fail "file could not say what ${item#"$app"/} is"
  case $kind in
    Mach-O*) [ "$item" = "$main" ] || fail "${item#"$app"/} is code this script does not sign" ;;
  esac
done < "$work/files"
mkdir "$work/stage"
staged="$work/stage/Agent MCR.app"
ditto "$app" "$staged"
xattr -cr "$staged"

# Submits a file and waits up to 30 minutes for Apple's answer. The
# submission's id is read first, so a wait that runs out still names it:
# `notarytool submit --wait` prints nothing on its standard output then. A
# refusal's log says which file and why.
notarize() {
  local file=$1 id status
  id=$(xcrun notarytool submit "$file" "${notary[@]}" --output-format json | plutil -extract id raw -o - -)
  [ -n "$id" ] || fail "Apple's notary service did not take $(basename "$file")"
  echo "notarytool: $(basename "$file") is submission $id; waiting for Apple"
  xcrun notarytool wait "$id" "${notary[@]}" --timeout 30m > /dev/null 2>&1 || true
  status=$(xcrun notarytool info "$id" "${notary[@]}" --output-format json | plutil -extract status raw -o - -) || status=
  echo "notarytool: $(basename "$file"): ${status:-no answer}"
  case $status in
    Accepted) ;;
    "In Progress")
      fail "Apple has not answered within 30 minutes: submission $id of $(basename "$file") is still in progress. A team's first submissions can take hours. \`xcrun notarytool info $id\` says when it is done. A new run signs and submits again; Apple then answers within minutes as a rule." ;;
    *)
      xcrun notarytool log "$id" "${notary[@]}" >&2 || true
      fail "Apple did not notarize $(basename "$file"): ${status:-no answer}" ;;
  esac
}

# Up to three tries, for the calls known to fail for a moment on a CI
# runner: hdiutil finds its image busy, and Apple does not serve a ticket
# yet right after it accepted the file
retry() {
  local try
  for try in 1 2 3; do
    if "$@"; then
      return 0
    fi
    if [ "$try" != 3 ]; then
      echo "$1 failed (try $try of 3); trying again in $((try * 15)) seconds"
      sleep $((try * 15))
    fi
  done
  return 1
}

# Two answers: codesign's check of the notarization, which is the same on
# every Mac (it asks Apple, so it gets three tries), and Gatekeeper's own, as
# a Mac that downloaded the file gives it. Gatekeeper's is required, except
# where `spctl --status` says in so many words that it is switched off: there
# spctl has no such answer to give and codesign's stands. Any other state,
# or none, fails (review 17984, 2).
gatekeeper() {
  local file=${*: -1} answer accepted=yes state
  retry codesign --verify --strict -R="notarized" --check-notarization "$file" || fail "codesign does not find $(basename "$file") notarized"
  # Both: spctl accepts (its exit status) and names the notarized source
  answer=$(spctl --assess -vv "$@" 2>&1) || accepted=no
  echo "$answer"
  if [ "$accepted" = yes ] && grep -qx 'source=Notarized Developer ID' <<<"$answer"; then
    return 0
  fi
  # `spctl --status` exits 1 when it says "assessments disabled"
  state=$(spctl --status 2>&1) || true
  if [ "$state" != "assessments disabled" ]; then
    fail "Gatekeeper does not accept $file as notarized (spctl --status: ${state:-no answer})"
  fi
  echo "::warning::Gatekeeper is switched off on this Mac (spctl --status), so spctl's answer above about $(basename "$file") does not count; codesign finds it notarized"
}

codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" ${keychain[@]+"${keychain[@]}"} "$staged"
codesign --verify --deep --strict "$staged"
# The whole answer first, as in check-bundle.sh (review 17714 P3-1)
signature=$(codesign -dvv "$staged" 2>&1)
grep -q '^Authority=Developer ID Application: ' <<<"$signature" || fail "The app is not signed with a Developer ID Application certificate"
grep -q '^CodeDirectory .*flags=0x[0-9a-f]*(.*runtime' <<<"$signature" || fail "The app is not signed with the hardened runtime"
grep -q '^Timestamp=' <<<"$signature" || fail "The app's signature has no secure timestamp"
grep '^Authority=Developer ID Application: \|^TeamIdentifier=' <<<"$signature"

ditto -c -k --keepParent "$staged" "$work/app.zip"
notarize "$work/app.zip"
retry xcrun stapler staple "$staged" || fail "The app's ticket could not be stapled"
xcrun stapler validate "$staged"
gatekeeper --type execute "$staged"

mkdir -p "$out"
dmg="$out/Agent-MCR_${version}_universal.dmg"
ln -s /Applications "$work/stage/Applications"
retry hdiutil create -quiet -volname "Agent MCR" -srcfolder "$work/stage" -fs HFS+ -format UDZO -ov "$dmg" || fail "hdiutil could not make the disk image"
codesign --force --timestamp --sign "$SIGN_IDENTITY" ${keychain[@]+"${keychain[@]}"} "$dmg"
notarize "$dmg"
retry xcrun stapler staple "$dmg" || fail "The disk image's ticket could not be stapled"
xcrun stapler validate "$dmg"
gatekeeper --type open --context context:primary-signature "$dmg"

(cd "$out" && shasum -a 256 -- "Agent-MCR_${version}_universal.dmg" > SHA256SUMS && cat SHA256SUMS)
