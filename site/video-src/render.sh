#!/usr/bin/env bash
# Render the landing-page hero video once per site language:
#   site/video/gitoodo-flow.<lang>.{mp4,webm,jpg,vtt}
# plus gitoodo-flow.{mp4,webm,jpg} as an English copy for older pages.
# compose.mjs builds one HyperFrames project per language from captions/<lang>.json and the app
# shots in assets/shots/<lang>/ (capture.mjs); the poster is frame 0.
# Needs: npm install at the repo root (gsap), ffmpeg, npx hyperframes.
# Usage: ./render.sh [lang ...]   (default: all languages)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
out="$repo/site/video"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

langs=("$@")
[ ${#langs[@]} -eq 0 ] && langs=(de en es ar hi zh-Hans)
mkdir -p "$out"

for lang in "${langs[@]}"; do
  project="$tmp/$lang"
  node "$here/compose.mjs" "$lang" "$project" "$out/gitoodo-flow.$lang.vtt"
  # gsap is copied from node_modules at render time (GreenSock licence, not vendored).
  mkdir -p "$project/vendor"
  cp "$repo/node_modules/gsap/dist/gsap.min.js" "$project/vendor/"
  (
    cd "$project"
    npx --yes hyperframes check --json >"$tmp/$lang.log" 2>&1 &&
      npx --yes hyperframes render -o "$tmp/$lang.mp4" --fps 30 --quality delivery >>"$tmp/$lang.log" 2>&1
  ) || { tail -40 "$tmp/$lang.log"; exit 1; }
  # H.264 for every browser, VP9 for smaller downloads, frame 0 (the composed title) as poster.
  ffmpeg -loglevel error -y -i "$tmp/$lang.mp4" -an -c:v libx264 -preset slow -crf 26 -pix_fmt yuv420p \
    -profile:v high -movflags +faststart "$out/gitoodo-flow.$lang.mp4"
  ffmpeg -loglevel error -y -i "$tmp/$lang.mp4" -an -c:v libvpx-vp9 -b:v 0 -crf 44 -row-mt 1 \
    -deadline good -cpu-used 2 "$out/gitoodo-flow.$lang.webm"
  ffmpeg -loglevel error -y -i "$tmp/$lang.mp4" -frames:v 1 -q:v 4 "$out/gitoodo-flow.$lang.jpg"
done

# Unsuffixed files: the English video, for pages that do not pick a language yet.
if [ -f "$out/gitoodo-flow.en.mp4" ]; then
  for ext in mp4 webm jpg; do cp "$out/gitoodo-flow.en.$ext" "$out/gitoodo-flow.$ext"; done
fi
ls -l "$out"
