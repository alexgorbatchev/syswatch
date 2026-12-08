#!/usr/bin/env bash
# Package a built desktop app: an application bundle on macOS, an archive that
# unpacks into a prefix such as ~/.local on Linux. Writes dist/syswatch-app-*.
#
# The second argument is a directory of syswatch commands the app can install on
# hosts, one for every platform. Without it the package carries none.
set -euo pipefail

cd "$(dirname "$0")/.."
target=${1:-$(rustc -vV | sed -n "s/^host: //p")}
hosts=${2:-}
version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -r ".packages[] | select(.name == \"syswatch-gui\") | .version")
arch=${target%%-*}
binary="target/$target/release/syswatch-gui"
packaging=crates/gui/packaging
font_license=crates/gui/assets/fonts/OFL.txt

mkdir -p dist .tmp
stage=$(mktemp -d .tmp/package-XXXXXX)
trap 'rm -rf "$stage"' EXIT

# Build the on-demand session lookup alongside the desktop binary.
add_sessions() {
  local os=$1 output=$2 go_arch
  case "$arch" in
    x86_64) go_arch=amd64 ;;
    aarch64) go_arch=arm64 ;;
    *) echo "package-app: no session lookup for $arch" >&2; return 1 ;;
  esac
  output="$PWD/$output"
  (
    cd crates/gui/sessions
    GOOS="$os" GOARCH="$go_arch" CGO_ENABLED=0 go build -mod=readonly -trimpath -ldflags="-s -w" -o "$output"
  )
}

# Put every host's command into $1.
add_hosts() {
  [ -n "$hosts" ] || return 0
  local platform
  mkdir -p "$1"
  for platform in linux-x86_64 linux-aarch64 macos-x86_64 macos-aarch64; do
    cp "$hosts/syswatch-$platform" "$1/"
    chmod 755 "$1/syswatch-$platform"
  done
}

case "$target" in
  *-apple-darwin)
    name="syswatch-app-macos-$arch-$version"
    archive="$name.tar.gz"
    bundle="$stage/volume/SysWatch.app"
    contents="$bundle/Contents"
    mkdir -p "$contents/MacOS" "$contents/Resources" "$stage/syswatch.iconset"
    cp "$binary" "$contents/MacOS/"
    add_sessions darwin "$contents/MacOS/syswatch-agent-sessions"
    codesign --force --sign - "$contents/MacOS/syswatch-agent-sessions"
    # What reads every process as root, when the person allows it.
    cp "target/$target/release/syswatch-reader" "$contents/MacOS/"
    codesign --force --sign - "$contents/MacOS/syswatch-reader"
    sed "s/@VERSION@/$version/" "$packaging/Info.plist" >"$contents/Info.plist"
    cp LICENSE "$contents/Resources/LICENSE"
    cp "$font_license" "$contents/Resources/MapleMono-OFL.txt"
    for size in 16 32 128 256 512; do
      for scale in 1 2; do
        suffix=$([ "$scale" = 2 ] && echo @2x || true)
        sips -z $((size * scale)) $((size * scale)) "$packaging/icon.png" \
          --out "$stage/syswatch.iconset/icon_${size}x$size$suffix.png" >/dev/null
      done
    done
    iconutil -c icns "$stage/syswatch.iconset" -o "$contents/Resources/syswatch.icns"
    add_hosts "$contents/Resources/hosts"
    # Ad hoc: there is no Apple developer identity to sign with.
    codesign --force --sign - "$bundle"
    codesign --verify --strict "$bundle"
    tar czf "dist/$archive" -C "$stage/volume" SysWatch.app
    ln -s /Applications "$stage/volume/Applications"
    hdiutil create -ov -volname SysWatch -srcfolder "$stage/volume" -format UDZO "dist/$name.dmg"
    ;;
  *-linux-gnu)
    name="syswatch-app-linux-$arch-$version"
    archive="$name.tar.gz"
    root="$stage/$name"
    install -Dm755 "$binary" "$root/bin/syswatch-gui"
    add_sessions linux "$root/bin/syswatch-agent-sessions"
    install -Dm644 "$packaging/syswatch.desktop" "$root/share/applications/syswatch.desktop"
    install -Dm644 "$packaging/icon.svg" "$root/share/icons/hicolor/scalable/apps/syswatch.svg"
    add_hosts "$root/lib/syswatch/hosts"
    install -Dm644 LICENSE "$root/share/doc/syswatch/LICENSE"
    install -Dm644 "$font_license" "$root/share/doc/syswatch/MapleMono-OFL.txt"
    tar czf "dist/$archive" -C "$stage" "$name"
    ;;
  *)
    echo "package-app: no desktop package for $target" >&2
    exit 1
    ;;
esac
echo "dist/$archive"
