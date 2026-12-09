#!/usr/bin/env bash
# Sign, notarize and staple the Apple Silicon app of a built release, and put it
# in a disk image that is signed, notarized and stapled too.
#
#   SIGNING_IDENTITY  a Developer ID Application identity (name or SHA-1)
#   NOTARY_PROFILE    a notarytool keychain profile (default AppleNotarization)
#   NOTARY_KEYCHAIN   the keychain that holds it (optional)
set -euo pipefail

cd "$(dirname "$0")/../.."
identity=${SIGNING_IDENTITY:?set SIGNING_IDENTITY to a Developer ID Application identity}
profile=${NOTARY_PROFILE:-AppleNotarization}
version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -r '.packages[] | select(.name == "syswatch") | .version')
out="dist/release/$version"
name="syswatch-app-macos-aarch64-$version"
archive="$out/$name.tar.gz"
test -s "$archive" || {
  echo "release: $archive is missing; run just release-build" >&2
  exit 1
}

mkdir -p .tmp
work=$(mktemp -d .tmp/sign-XXXXXX)
trap 'rm -rf "$work"' EXIT
notary=(--keychain-profile "$profile")
[ -z "${NOTARY_KEYCHAIN:-}" ] || notary+=(--keychain "$NOTARY_KEYCHAIN")

sign() {
  codesign --force --options runtime --timestamp --sign "$identity" "$@"
}

# Send a file to Apple and wait for its verdict, keeping the log beside it.
notarize() {
  local file=$1 result id status
  result=$(xcrun notarytool submit "$file" "${notary[@]}" --wait --timeout 1h --output-format json)
  id=$(jq -r .id <<<"$result")
  status=$(jq -r .status <<<"$result")
  xcrun notarytool log "$id" "${notary[@]}" "$work/notary-$id.json" >/dev/null
  echo "notarization $id: $status" >&2
  [ "$status" = Accepted ] || {
    cat "$work/notary-$id.json" >&2
    exit 1
  }
}

volume="$work/volume"
mkdir -p "$volume"
tar xzf "$archive" -C "$volume"
app="$volume/SysWatch.app"
contents="$app/Contents"

# Inside out: what the app installs on hosts and runs, then the app.
for binary in "$contents"/Resources/hosts/syswatch-macos-* "$contents"/MacOS/*; do
  [ "$binary" = "$contents/MacOS/syswatch-gui" ] || sign "$binary"
done
sign "$app"
codesign --verify --deep --strict --verbose=2 "$app"

ditto -c -k --sequesterRsrc --keepParent "$app" "$work/$name.zip"
notarize "$work/$name.zip"
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=4 "$app"

ln -s /Applications "$volume/Applications"
dmg="$out/$name.dmg"
rm -f "$dmg"
hdiutil create -quiet -volname SysWatch -srcfolder "$volume" -format UDZO "$dmg"
codesign --force --timestamp --sign "$identity" "$dmg"
notarize "$dmg"
xcrun stapler staple "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=4 "$dmg"

# What people get is what was checked.
mount=$(mktemp -d /tmp/syswatch-dmg.XXXXXX)
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$dmg"
trap 'hdiutil detach -quiet "$mount" 2>/dev/null || true; rm -rf "$work" "$mount"' EXIT
xcrun stapler validate "$mount/SysWatch.app"
spctl --assess --type execute --verbose=4 "$mount/SysWatch.app"
echo "release: signed and notarized $dmg" >&2
