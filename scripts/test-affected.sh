#!/usr/bin/env bash
# Run the tests of every crate whose inputs differ from a base revision.
set -euo pipefail

cd "$(dirname "$0")/.."
base=${1:-$(git merge-base HEAD origin/main)}
files=$({ git diff --name-only "$base" --; git ls-files --others --exclude-standard; } | sort -u)

reader=0 core=0 terminal=0 gui=0 mobile=0 profiling=0
all() { reader=1 core=1 terminal=1 gui=1 mobile=1 profiling=1; }
while IFS= read -r file; do
  case "$file" in
    # Core and the GUI build on the reader.
    crates/reader/*) all ;;
    # The GUI and CLI both build on core.
    crates/core/* | Cargo.toml | Cargo.lock | .cargo/* | rust-toolchain*) all ;;
    crates/cli/* | skills/*) terminal=1 ;;
    # Profiling opens the app, and the phone app is made of its pieces.
    crates/gui/*) gui=1 mobile=1 profiling=1 ;;
    crates/pairing/*) gui=1 mobile=1 profiling=1 ;;
    crates/mobile/*) mobile=1 ;;
    crates/profile/*) profiling=1 ;;
  esac
done <<<"$files"

selected=()
[ "$reader" = 1 ] && selected+=(reader)
[ "$core" = 1 ] && selected+=(core)
[ "$terminal" = 1 ] && selected+=(terminal)
[ "$gui" = 1 ] && selected+=(gui)
[ "$mobile" = 1 ] && selected+=(mobile)
[ "$profiling" = 1 ] && selected+=(profiling)
if [ ${#selected[@]} -eq 0 ]; then
  echo "test-affected: no crate inputs differ from $base"
  exit 0
fi
echo "test-affected: ${selected[*]} (base $base)"
for module in "${selected[@]}"; do
  just "$module" test
done
