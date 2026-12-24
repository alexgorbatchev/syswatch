#!/usr/bin/env bash
# Build every release asset on this Mac into dist/release/<version>/.
#
# macOS builds run here; Linux builds run in containers through Docker
# (scripts/release/Dockerfile). linux/arm64 runs on the current Docker host,
# linux/amd64 on RELEASE_AMD64_CONTEXT when set (a Docker context name), else on
# the current one, where an Apple Silicon Mac emulates it. ANDROID_KEYSTORE names the key
# the phone app is signed with (scripts/package-android.sh).
set -euo pipefail

cd "$(dirname "$0")/../.."
[ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || {
  echo "release: build on an Apple Silicon Mac" >&2
  exit 1
}

: "${ANDROID_KEYSTORE:?set ANDROID_KEYSTORE to the key the phone app is signed with}"
test -f "$ANDROID_KEYSTORE" || {
  echo "release: there is no key at $ANDROID_KEYSTORE" >&2
  exit 1
}

version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -r '.packages[] | select(.name == "syswatch") | .version')
out="dist/release/$version"
rust_version=$(rustc -V | awk '{ print $2 }')
go_version=$(awk '$1 == "go" { print $2 }' crates/gui/sessions/go.mod)
amd64_context=${RELEASE_AMD64_CONTEXT:-$(docker context show)}

rm -rf "$out"
mkdir -p "$out" .tmp
work=$(mktemp -d .tmp/release-XXXXXX)
trap 'rm -rf "$work"' EXIT

step() { printf '\n==> %s\n' "$*" >&2; }

# One stage of the Dockerfile, for a platform, into a directory.
linux() {
  local context=$1 platform=$2 stage=$3 dest=$4
  shift 4
  docker --context "$context" buildx build \
    --platform "$platform" \
    --file scripts/release/Dockerfile \
    --build-arg RUST_VERSION="$rust_version" \
    --build-arg GO_VERSION="$go_version" \
    --target "$stage" \
    --output "type=local,dest=$dest" \
    "$@" .
}

# A command archive as the release names it: the binary and the license.
archive() {
  local binary=$1 name=$2 stage="$work/archive-$2"
  mkdir -p "$stage"
  cp "$binary" "$stage/syswatch"
  cp LICENSE "$stage/"
  tar czf "$out/$name-$version.tar.gz" -C "$stage" syswatch LICENSE
}

step "Checking formatting, lints and tests on macOS"
cargo fmt --all -- --check
cargo clippy --locked -- -W clippy::all
cargo test --locked

step "Building the commands for macOS"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  rustup target add "$target" >/dev/null
  cargo build --release --locked -p syswatch --target "$target"
done
archive target/aarch64-apple-darwin/release/syswatch syswatch-macos-aarch64
archive target/x86_64-apple-darwin/release/syswatch syswatch-macos-x86_64
target/aarch64-apple-darwin/release/syswatch --version
target/aarch64-apple-darwin/release/syswatch --help >/dev/null
if arch -x86_64 /usr/bin/true 2>/dev/null; then
  arch -x86_64 target/x86_64-apple-darwin/release/syswatch --version
fi

step "Building and testing the commands for Linux"
linux "$(docker context show)" linux/arm64 commands "$work/commands-arm64"
linux "$amd64_context" linux/amd64 commands "$work/commands-amd64" --build-arg TEST=0
linux "$amd64_context" linux/amd64 armv5te "$work/commands-armv5te"
archive "$work/commands-amd64/syswatch-x86_64-unknown-linux-gnu" syswatch-linux-x86_64
archive "$work/commands-amd64/syswatch-x86_64-unknown-linux-musl" syswatch-linux-x86_64-static
archive "$work/commands-arm64/syswatch-aarch64-unknown-linux-gnu" syswatch-linux-aarch64
archive "$work/commands-arm64/syswatch-aarch64-unknown-linux-musl" syswatch-linux-aarch64-static
archive "$work/commands-armv5te/syswatch-armv5te-unknown-linux-musleabi" syswatch-linux-armv5te-static

# The commands every app can install on hosts.
hosts="$work/hosts"
mkdir -p "$hosts"
cp "$work/commands-amd64/syswatch-x86_64-unknown-linux-musl" "$hosts/syswatch-linux-x86_64"
cp "$work/commands-arm64/syswatch-aarch64-unknown-linux-musl" "$hosts/syswatch-linux-aarch64"
cp target/x86_64-apple-darwin/release/syswatch "$hosts/syswatch-macos-x86_64"
cp target/aarch64-apple-darwin/release/syswatch "$hosts/syswatch-macos-aarch64"

step "Packaging the app for macOS"
(cd crates/gui/sessions && go test -mod=readonly ./...)
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  just gui package "$target" "$PWD/$hosts"
  cp "dist/syswatch-app-macos-${target%%-*}-$version.tar.gz" "$out/"
done

step "Packaging the phone app"
rustup target add aarch64-linux-android >/dev/null
just mobile package release
bash scripts/release/check-apk.sh dist/syswatch.apk "$version"
cp dist/syswatch.apk "$out/syswatch-android-$version.apk"

# Before the long Linux builds, while someone is likely still at the screen.
step "Launching the app for macOS"
mkdir -p "$out/launch"
bash scripts/smoke-app.sh "$out/syswatch-app-macos-aarch64-$version.tar.gz" \
  "$out/launch/launch-syswatch-app-macos-aarch64-$version.png"

step "Packaging and launching the app for Linux"
linux "$(docker context show)" linux/arm64 app "$work/app-arm64" --build-context "hosts=$hosts"
linux "$amd64_context" linux/amd64 app "$work/app-amd64" --build-context "hosts=$hosts"
cp "$work"/app-*/*.tar.gz "$out/"
cp "$work"/app-*/launch-*.png "$out/launch/"

expected=(
  syswatch-linux-x86_64 syswatch-linux-aarch64 syswatch-linux-x86_64-static
  syswatch-linux-aarch64-static syswatch-linux-armv5te-static
  syswatch-macos-x86_64 syswatch-macos-aarch64
  syswatch-app-linux-x86_64 syswatch-app-linux-aarch64
  syswatch-app-macos-x86_64 syswatch-app-macos-aarch64
)
for name in "${expected[@]}"; do
  test -s "$out/$name-$version.tar.gz" || {
    echo "release: $name-$version.tar.gz is missing" >&2
    exit 1
  }
done
step "Built ${#expected[@]} archives and the phone app into $out"
