#!/usr/bin/env bash
# Renders the disk image window background (scripts/dmg/background.tiff, 660x400 pt with a 2x
# representation) from the brand lockup. Run after a brand change and commit the result.
# Colours and type follow DESIGN.md: white surface, ink-muted caption, 1px line-strong arrow.
# Needs ImageMagick (`magick`). Icon positions must match scripts/dmg/settings.py.
set -euo pipefail
cd "$(dirname "$0")/../.."

out="scripts/dmg/background.tiff"
font="/System/Library/Fonts/SFNS.ttf"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

render() { # scale
  local s="$1" w=$((660 * $1)) h=$((400 * $1))
  magick -background none -density $((72 * s * 3)) assets/brand/gitoodo-lockup.svg \
    -resize "$((176 * s))x" "$work/lockup@$s.png"
  # Arrow between the app (x 180) and Applications (x 480), at icon height (y 200).
  magick -size "${w}x${h}" xc:'#ffffff' \
    "$work/lockup@$s.png" -gravity north -geometry "+0+$((40 * s))" -composite \
    -gravity northwest -stroke '#c4c4cc' -strokewidth "$s" -fill none \
    -draw "line $((262 * s)),$((200 * s)) $((396 * s)),$((200 * s))" \
    -draw "polyline $((388 * s)),$((192 * s)) $((397 * s)),$((200 * s)) $((388 * s)),$((208 * s))" \
    -stroke none -fill '#52525b' -font "$font" -pointsize $((13 * s)) \
    -gravity north -annotate "+0+$((330 * s))" 'Drag Gitoodo to Applications' \
    -depth 8 -units PixelsPerInch -density $((72 * s)) "$work/bg@$s.png"
}
render 1
render 2
tiffutil -cathidpicheck "$work/bg@1.png" "$work/bg@2.png" -out "$out"
echo "wrote $out"
