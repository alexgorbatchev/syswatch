#!/usr/bin/env bash
# Build the phone app into dist/syswatch.apk with the SDK's own tools.
#
# usage: package-android.sh [release|profiling] [target ...]
#
# Emulators crash in the labels debug builds give graphics objects. Profiling builds
# are quicker than release ones. Targets default to aarch64-linux-android, which
# phones are; emulators on a PC are x86_64-linux-android.
#
# Android replaces an app only with one of the same signer. ANDROID_KEYSTORE names the
# key, and ANDROID_KEYSTORE_PASS its password where it is not "android". Without them the
# package is signed with a key made here, kept in .state/ so that a newer build can
# replace an installed one.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
# shellcheck source=scripts/android-env.sh
source scripts/android-env.sh

profile=${1:-release}
shift || true
targets=("$@")
[ ${#targets[@]} -gt 0 ] || targets=(aarch64-linux-android)

for target in "${targets[@]}"; do
  cargo build --locked -p syswatch-mobile --lib --target "$target" --profile "$profile"
done

mkdir -p "$root/.cache"
work=$(mktemp -d "$root/.cache/apk.XXXXXX")
trap 'rm -rf "$work"' EXIT
source=crates/mobile/android

# Where the source of a crate is.
crate() {
  dirname "$(cargo metadata --format-version 1 --locked |
    python3 -I -c 'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == sys.argv[1]))' "$1")"
}
# The activity GPUI takes text through is part of its platform crate, and what puts a
# newer version in place of the installed one part of the updater's.
host=$(crate gpui-pre-mobile)/example/android/gradle/app/src/main/java/dev/gpui/mobile
updater=$(crate gpui-mobile-updater)/android/java

version=$(cargo metadata --format-version 1 --locked --no-deps |
  python3 -I -c 'import json, sys; print(json.load(sys.stdin)["packages"][0]["version"])')
# Only a higher code replaces an installed app: tens of seconds since 1970, so that of any
# later build is higher, whatever its version is called.
"$ANDROID_TOOLS/aapt2" compile --dir $source/res -o "$work/res.zip"
"$ANDROID_TOOLS/aapt2" link -I "$ANDROID_PLATFORM" --manifest $source/AndroidManifest.xml \
  --version-code "$(date +%s | cut -c1-9)" --version-name "$version" \
  --java "$work/gen" -o "$work/app.apk" "$work/res.zip"

mkdir -p "$work/classes"
javac -nowarn -Xlint:-options -source 11 -target 11 -classpath "$ANDROID_PLATFORM" -d "$work/classes" \
  "$host/GpuiInputActivity.java" "$host/GpuiClipboard.java" \
  $(find "$source/java" "$updater" "$work/gen" -name '*.java') 2>&1 | { grep -v '^Note:' || true; }
"$ANDROID_TOOLS/d8" --release --min-api "$ANDROID_API" --lib "$ANDROID_PLATFORM" \
  --output "$work" $(find "$work/classes" -name '*.class')

for target in "${targets[@]}"; do
  case $target in
  aarch64-*) abi=arm64-v8a ;;
  x86_64-*) abi=x86_64 ;;
  esac
  mkdir -p "$work/lib/$abi"
  "$llvm/llvm-strip" -o "$work/lib/$abi/libsyswatch_mobile.so" \
    "target/$target/$profile/libsyswatch_mobile.so"
done
(cd "$work" && zip -q app.apk classes.dex && zip -q -r app.apk lib)

mkdir -p .state dist
key=${ANDROID_KEYSTORE:-.state/android-debug.keystore}
export ANDROID_KEYSTORE_PASS=${ANDROID_KEYSTORE_PASS:-android}
if [ -n "${ANDROID_KEYSTORE:-}" ]; then
  [ -f "$key" ] || { echo "there is no key at $key" >&2; exit 1; }
elif [ ! -f "$key" ]; then
  keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias syswatch \
    -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=SysWatch debug' 2>/dev/null
fi
"$ANDROID_TOOLS/zipalign" -f -P 16 4 "$work/app.apk" "$work/aligned.apk"
"$ANDROID_TOOLS/apksigner" sign --v4-signing-enabled false --ks "$key" \
  --ks-pass env:ANDROID_KEYSTORE_PASS --out dist/syswatch.apk "$work/aligned.apk"
echo "dist/syswatch.apk ($(du -h dist/syswatch.apk | cut -f1))"
