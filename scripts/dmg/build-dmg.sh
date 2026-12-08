#!/usr/bin/env bash
# Builds the Gitoodo disk image from an app bundle with dmgbuild (layout in settings.py, background
# from make-background.sh), then checks the layout with check-dmg.sh. Signing and notarizing the
# image are the caller's job (scripts/release-mac.sh). Usable on its own for a local, unsigned
# layout check of any built bundle; it never opens the app or a Finder window.
# Usage: bash scripts/dmg/build-dmg.sh <Gitoodo.app> <out.dmg>
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: $0 <Gitoodo.app> <out.dmg>" >&2; exit 2; }
app="$1"
out="$2"
here="$(cd "$(dirname "$0")" && pwd)"
[ -d "$app/Contents/MacOS" ] || { echo "error: not an app bundle: $app" >&2; exit 1; }
venv="${CARGO_TARGET_DIR:-$here/../../target}/dmgbuild-venv"
[ -x "$venv/bin/dmgbuild" ] || {
  python3 -m venv "$venv" && "$venv/bin/pip" install -q "dmgbuild==2.0.0"; }
rm -f "$out"
"$venv/bin/dmgbuild" -s "$here/settings.py" -D app="$app" \
  -D background="$here/background.tiff" Gitoodo "$out"
GITOODO_DMG_PYTHON="$venv/bin/python" bash "$here/check-dmg.sh" "$out"
