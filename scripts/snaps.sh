#!/usr/bin/env bash
# Renew the README's pictures of the made-up computer.
#
# Every `docs/images/<state>.png` the README shows is a screenshots state of the
# same name. All of them are taken before any replaces the old ones, and pictures
# the README no longer shows are removed.
set -euo pipefail

cd "$(dirname "$0")/.."
images=docs/images

states=()
while IFS= read -r state; do
  states+=("$state")
done < <(grep -oE "$images/[a-z0-9-]+\.png" README.md | sed -E "s|^$images/||; s|\.png$||" | sort -u)
if [ ${#states[@]} -eq 0 ]; then
  echo "README.md shows no $images/*.png" >&2
  exit 1
fi

mkdir -p .tmp
staging=$(mktemp -d "$PWD/.tmp/snaps.XXXXXX")
trap 'rm -rf "$staging"' EXIT

just gui screenshots capture "$staging" "${states[@]}"

mkdir -p "$images"
for state in "${states[@]}"; do
  mv "$staging/$state.png" "$images/$state.png"
done
for file in "$images"/*.png; do
  state=$(basename "$file" .png)
  if ! printf '%s\n' "${states[@]}" | grep -qxF "$state"; then
    rm "$file"
    echo "removed $file, which README.md no longer shows"
  fi
done
