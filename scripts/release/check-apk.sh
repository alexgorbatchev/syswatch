#!/usr/bin/env bash
# Fail unless a phone app package is one that installed apps can be replaced with.
#
#   check-apk.sh <package.apk> <version>
set -euo pipefail

cd "$(dirname "$0")/../.."
apk=${1:?usage: check-apk.sh <package.apk> <version>}
version=${2:?usage: check-apk.sh <package.apk> <version>}
# shellcheck source=scripts/android-env.sh
source scripts/android-env.sh

# The certificate of every installed app. Android refuses one of another signer, and
# removing the app to get past that deletes its hosts and its key.
signer=8e2300d3de2e1e2c3896601d5fccec30745b36fcc5f22ba348c6abc6cbebd517

test -s "$apk" || {
  echo "release: $apk is missing; run just release-build" >&2
  exit 1
}
found=$("$ANDROID_TOOLS/apksigner" verify --print-certs "$apk" |
  sed -n 's/.*certificate SHA-256 digest: //p' | sort -u)
[ "$found" = "$signer" ] || {
  echo "release: $apk is signed by ${found:-nobody}, not by $signer as installed apps are" >&2
  exit 1
}
badging=$("$ANDROID_TOOLS/aapt2" dump badging "$apk")
for expected in "package: name='io.github.alexgorbatchev.syswatch' " " versionName='$version' " \
  "native-code: 'arm64-v8a'"; do
  grep -qF -- "$expected" <<<"$badging" || {
    echo "release: $apk has no $expected" >&2
    exit 1
  }
done
