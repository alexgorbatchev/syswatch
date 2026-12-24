# Sourced: what cargo needs to build for Android with the NDK of the SDK.
#
# ANDROID_HOME and ANDROID_NDK_HOME name others than the newest ones installed.

case $(uname -s) in
Darwin) : "${ANDROID_HOME:=$HOME/Library/Android/sdk}" ;;
*) : "${ANDROID_HOME:=$HOME/Android/Sdk}" ;;
esac
newest() { find "$1" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -1; }
: "${ANDROID_NDK_HOME:=$(newest "$ANDROID_HOME/ndk")}"
if [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "no Android NDK; install one with: sdkmanager 'ndk;28.2.13676358'" >&2
  return 1
fi
export ANDROID_HOME ANDROID_NDK_HOME

# The oldest Android the app starts on: gpui-mobile needs 26 for Vulkan.
ANDROID_API=26
ANDROID_TOOLS=$(newest "$ANDROID_HOME/build-tools")
ANDROID_PLATFORM=$(newest "$ANDROID_HOME/platforms")/android.jar

llvm=$(newest "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt")/bin
for triple in aarch64-linux-android x86_64-linux-android; do
  name=${triple//-/_}
  upper=$(printf %s "$name" | tr '[:lower:]' '[:upper:]')
  export "CARGO_TARGET_${upper}_LINKER=$llvm/$triple$ANDROID_API-clang"
  # Android 15 may have pages of 16 KB.
  export "CARGO_TARGET_${upper}_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384"
  export "CC_$name=$llvm/$triple$ANDROID_API-clang"
  export "CXX_$name=$llvm/$triple$ANDROID_API-clang++"
  export "AR_$name=$llvm/llvm-ar"
  export "RANLIB_$name=$llvm/llvm-ranlib"
done
# The text shaper finds Android's fonts without fontconfig.
export RUST_FONTCONFIG_DLOPEN=on
