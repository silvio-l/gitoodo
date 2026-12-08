#!/usr/bin/env bash
# Checks the layout of a Gitoodo disk image without opening anything: mounts it read-only and
# hidden, then requires Gitoodo.app, the Applications link to /Applications, the background image
# and the icon positions of settings.py in the Finder layout (.DS_Store). Unmounts in any case.
# Usage: bash scripts/dmg/check-dmg.sh <Gitoodo.dmg>
# GITOODO_DMG_PYTHON: a Python with the ds_store module (dmgbuild's venv; build-dmg.sh sets it).
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: $0 <dmg>" >&2; exit 2; }
dmg="$1"
here="$(cd "$(dirname "$0")" && pwd)"
py="${GITOODO_DMG_PYTHON:-${CARGO_TARGET_DIR:-$here/../../target}/dmgbuild-venv/bin/python}"
mnt="$(mktemp -d)"
cleanup() { hdiutil detach -quiet "$mnt" 2>/dev/null || hdiutil detach -force -quiet "$mnt" 2>/dev/null || true; rmdir "$mnt" 2>/dev/null || true; }
trap cleanup EXIT
hdiutil attach -readonly -nobrowse -noautoopen -quiet -mountpoint "$mnt" "$dmg"
fail() { echo "dmg: FAIL $*" >&2; exit 1; }
[ -d "$mnt/Gitoodo.app/Contents/MacOS" ] || fail "Gitoodo.app missing"
[ -L "$mnt/Applications" ] && [ "$(readlink "$mnt/Applications")" = /Applications ] || fail "Applications link missing"
# dmgbuild stores the picture as .background.tiff (older tools used a .background folder).
bg="$(cd "$mnt" && find . -maxdepth 2 -path "./.background*" -type f | head -n 1)"
[ -n "$bg" ] || fail "background image missing"
"$py" - "$mnt" "$here/settings.py" <<'PY'
import ast, sys
from ds_store import DSStore
mnt, settings = sys.argv[1], sys.argv[2]
tree = ast.parse(open(settings).read())
want = {}
for node in tree.body:
    if isinstance(node, ast.Assign) and getattr(node.targets[0], "id", "") == "icon_locations":
        for k, v in zip(node.value.keys, node.value.values):
            name = "Gitoodo.app" if isinstance(k, ast.Name) else k.value
            want[name] = tuple(ast.literal_eval(v))
got, background = {}, None
with DSStore.open(f"{mnt}/.DS_Store", "r") as d:
    for e in d:
        if e.code == b"Iloc":
            got[e.filename] = tuple(e.value[:2])
        if e.code == b"icvp" and e.filename == ".":
            background = e.value.get("backgroundType")
bad = {k: (v, got.get(k)) for k, v in want.items() if got.get(k) != v}
if bad:
    sys.exit(f"dmg: FAIL icon positions (wanted, found): {bad}")
if background != 2:
    sys.exit(f"dmg: FAIL the window has no background picture (backgroundType {background})")
print(f"dmg: ok  icons {got}, background picture set")
PY
echo "dmg: ok  $(basename "$dmg"): Gitoodo.app, Applications -> /Applications, $bg"
