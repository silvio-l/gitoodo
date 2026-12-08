#!/usr/bin/env bash
# Rebuild assets/fonts/noto-sans-sc-subset.woff2 after the Chinese captions changed.
# The full Noto Sans SC is 17 MB; the video only needs the characters of captions/zh-Hans.json.
# Needs: pyftsubset (pip install fonttools brotli) and the variable font from
# https://github.com/google/fonts/tree/main/ofl/notosanssc (SIL OFL 1.1, see assets/fonts/OFL-NotoSansSC.txt).
# Usage: ./subset-sc.sh path/to/NotoSansSC[wght].ttf
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
font="${1:?path to NotoSansSC[wght].ttf}"
text="$(mktemp)"
trap 'rm -f "$text"' EXIT
node -e '
  const c = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
  const all = [];
  const walk = (v) => (typeof v === "string" ? all.push(v) : Object.values(v).forEach(walk));
  walk(c);
  process.stdout.write(all.join(""));
' "$here/captions/zh-Hans.json" >"$text"
pyftsubset "$font" --text-file="$text" --layout-features='*' --flavor=woff2 \
  --output-file="$here/assets/fonts/noto-sans-sc-subset.woff2"
ls -l "$here/assets/fonts/noto-sans-sc-subset.woff2"
