#!/usr/bin/env bash
# Builds dist/Timebridge.dmg: the app and an Applications link on the drag-to-install background.
# Needs rsvg-convert (brew install librsvg); installs dmgbuild into .venv-dmg on first run.
set -euo pipefail
cd "$(dirname "$0")/.."

[ -d dist/Timebridge.app ] || ./scripts/bundle-macos.sh

python3 scripts/dmg-background.py >| dist/dmg-background.svg
rsvg-convert -w 660 -h 420 dist/dmg-background.svg -o dist/dmg-background.png
rsvg-convert -w 1320 -h 840 dist/dmg-background.svg -o dist/dmg-background@2x.png
tiffutil -cathidpicheck dist/dmg-background.png dist/dmg-background@2x.png -out dist/dmg-background.tiff 2>/dev/null

if [ ! -x .venv-dmg/bin/dmgbuild ]; then
  python3 -m venv .venv-dmg
  .venv-dmg/bin/pip install -q dmgbuild
fi
rm -f dist/Timebridge.dmg
.venv-dmg/bin/dmgbuild -s scripts/dmg-settings.py \
  -D app=dist/Timebridge.app -D background=dist/dmg-background.tiff \
  "Timebridge" dist/Timebridge.dmg
echo "Built dist/Timebridge.dmg"
