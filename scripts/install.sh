#!/bin/bash
# Install or update Timebridge from the latest GitHub release.
#
# Files downloaded by a browser get macOS's quarantine flag, which makes
# Gatekeeper block an app that isn't notarized. Files downloaded from the
# command line don't, so this script installs without `xattr` or
# right-click → Open.
#
# Usage: scripts/install.sh [tag]     (default: latest release)
set -euo pipefail

REPO="v-dmytro-bunin/timebridge"
TAG="${1:-}"
DEST="/Applications"

# The repo is private, so downloads go through the GitHub CLI's login.
if ! command -v gh >/dev/null; then
  echo "Needs the GitHub CLI: brew install gh && gh auth login" >&2
  exit 1
fi

work="$(mktemp -d)"
mnt="$work/mnt"
trap 'hdiutil detach -quiet "$mnt" 2>/dev/null || true; rm -rf "$work"' EXIT

echo "Downloading ${TAG:-latest release}…"
command gh release download $TAG -R "$REPO" -p 'Timebridge-*.dmg*' -D "$work"

dmg="$(ls "$work"/Timebridge-*.dmg)"
want="$(awk '{print $1}' "$dmg.sha256")"
have="$(shasum -a 256 "$dmg" | awk '{print $1}')"
[[ -n "$want" && "$want" == "$have" ]] || { echo "Checksum mismatch, not installing" >&2; exit 1; }

hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$dmg"

if pgrep -xq timebridge; then
  echo "Quitting the running Timebridge…"
  osascript -e 'quit app "Timebridge"' 2>/dev/null || pkill -x timebridge || true
  sleep 1
fi

rm -rf "$DEST/Timebridge.app"
ditto "$mnt/Timebridge.app" "$DEST/Timebridge.app"

echo "Installed $(basename "$dmg" .dmg) to $DEST"
open "$DEST/Timebridge.app"
