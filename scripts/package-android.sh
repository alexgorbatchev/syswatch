#!/usr/bin/env bash
# Build the phone app into dist/syswatch.apk with the SDK's own tools.
#
# usage: package-android.sh [release|profiling] [target ...]
#
# Emulators crash in the labels debug builds give graphics objects. Profiling builds
# are quicker than release ones. Targets default to aarch64-linux-android, which
# phones are; emulators on a PC are x86_64-linux-android. The package is signed with a
# key made here, kept in .state/ so that a newer build can replace an installed one.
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

work=$(mktemp -d "$root/.cache/apk.XXXXXX")
trap 'rm -rf "$work"' EXIT
source=crates/mobile/android

# The activity GPUI takes text through is part of its platform crate.
platform=$(cargo metadata --format-version 1 --locked |
  python3 -I -c 'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "gpui-pre-mobile"))')
host=$(dirname "$platform")/example/android/gradle/app/src/main/java/dev/gpui/mobile

version=$(cargo metadata --format-version 1 --locked --no-deps |
  python3 -I -c 'import json, sys; print(json.load(sys.stdin)["packages"][0]["version"])')
"$ANDROID_TOOLS/aapt2" compile --dir $source/res -o "$work/res.zip"
"$ANDROID_TOOLS/aapt2" link -I "$ANDROID_PLATFORM" --manifest $source/AndroidManifest.xml \
  --version-code "$(date +%s | cut -c1-9)" --version-name "$version" \
  --java "$work/gen" -o "$work/app.apk" "$work/res.zip"

mkdir -p "$work/classes"
javac -nowarn -Xlint:-options -source 11 -target 11 -classpath "$ANDROID_PLATFORM" -d "$work/classes" \
  "$host/GpuiInputActivity.java" "$host/GpuiClipboard.java" \
  $(find "$source/java" "$work/gen" -name '*.java') 2>&1 | grep -v '^Note:' || true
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
key=.state/android-debug.keystore
if [ ! -f "$key" ]; then
  keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias syswatch \
    -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=SysWatch debug' 2>/dev/null
fi
"$ANDROID_TOOLS/zipalign" -f -P 16 4 "$work/app.apk" "$work/aligned.apk"
"$ANDROID_TOOLS/apksigner" sign --ks "$key" --ks-pass pass:android --out dist/syswatch.apk "$work/aligned.apk"
rm -f dist/syswatch.apk.idsig
echo "dist/syswatch.apk ($(du -h dist/syswatch.apk | cut -f1))"
