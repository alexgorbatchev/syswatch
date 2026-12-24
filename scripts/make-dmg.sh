#!/usr/bin/env bash
# Put a folder in the disk image people get SysWatch in, in place of an older one.
# macOS says "Resource busy" at times, more often on a busy Mac, so it is tried again.
#
#   make-dmg.sh <folder> <image.dmg>
set -euo pipefail

folder=$1 image=$2
for wait in 5 10 20 0; do
  hdiutil create -ov -volname SysWatch -srcfolder "$folder" -format UDZO "$image" && exit 0
  sleep "$wait"
done
echo "could not make $image" >&2
exit 1
