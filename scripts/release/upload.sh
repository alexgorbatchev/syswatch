#!/usr/bin/env bash
# Put a built and signed release on GitHub as a draft, with its checksums, and
# check what GitHub serves against what was built.
#
#   upload.sh <notes.md>
set -euo pipefail

cd "$(dirname "$0")/../.."
notes=${1:?usage: upload.sh <notes.md>}
test -s "$notes" || {
  echo "release: $notes is empty" >&2
  exit 1
}
version=$(cargo metadata --locked --no-deps --format-version 1 |
  jq -r '.packages[] | select(.name == "syswatch") | .version')
tag="v$version"
out="dist/release/$version"

# The assets come from the tagged source, which GitHub has.
[ -z "$(git status --porcelain --untracked-files=no)" ] || {
  echo "release: commit or set aside tracked changes first" >&2
  exit 1
}
remote=$(git ls-remote origin "refs/tags/$tag^{}" | awk '{ print $1 }')
[ -n "$remote" ] || {
  echo "release: push the tag first: git push origin $tag" >&2
  exit 1
}
[ "$remote" = "$(git rev-parse HEAD)" ] || {
  echo "release: origin's $tag is $remote, not the checked out $(git rev-parse --short HEAD)" >&2
  exit 1
}
if gh release view "$tag" >/dev/null 2>&1; then
  echo "release: $tag already exists on GitHub" >&2
  exit 1
fi
test -s "$out/syswatch-app-macos-aarch64-$version.dmg" || {
  echo "release: the signed disk image is missing; run just release-sign" >&2
  exit 1
}

assets=("$out"/*.tar.gz "$out"/*.dmg)
(cd "$out" && shasum -a 256 -- *.tar.gz *.dmg >SHA256SUMS)
prerelease=()
[[ "$version" != *-* ]] || prerelease=(--prerelease)
gh release create "$tag" --draft --verify-tag ${prerelease[@]+"${prerelease[@]}"} \
  --title "SysWatch $version" --notes-file "$notes" \
  "${assets[@]}" "$out/SHA256SUMS"

mkdir -p .tmp
check=$(mktemp -d .tmp/upload-XXXXXX)
trap 'rm -rf "$check"' EXIT
gh release download "$tag" --dir "$check"
(cd "$check" && shasum -a 256 -c SHA256SUMS)
diff <(cd "$check" && ls) <(cd "$out" && ls -p | grep -v /)
echo "release: draft $tag holds ${#assets[@]} assets and SHA256SUMS, as built" >&2
