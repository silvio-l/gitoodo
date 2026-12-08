#!/usr/bin/env bash
# Builds the pre-launch website (docs/release.md, "Pre-launch site"): the public page before the
# first release. No download buttons, no one-line install and no installers beside the page; the
# download section says "coming soon" and offers the contact form, which posts as the live sender.
# The repository is linked as in the public-repo build. The docs badge reads "dev" with a
# pre-release tooltip. The result is site/dist, checked by `npm run site:links:prelaunch` (every
# internal link and anchor resolves, CNAME). This script publishes nothing.
#
# Usage: bash scripts/site-prelaunch.sh
#   Refuses a site/releases.json that names a release (then the release site is due:
#   scripts/release-site.sh) and GITOODO_DOCS_VERSION.
set -euo pipefail
cd "$(dirname "$0")/.."

python3 -I - site/releases.json <<'PY' || exit 1
import json, sys
if json.load(open(sys.argv[1])) != {"release": None}:
    sys.exit("error: site/releases.json names a release; build the release site instead (scripts/release-site.sh)")
PY
[ -z "${GITOODO_DOCS_VERSION:-}" ] || {
  echo "error: GITOODO_DOCS_VERSION is set: the pre-launch site names no release" >&2; exit 1; }

npm run site:build:prelaunch
npm run site:links:prelaunch
echo "site/dist holds the pre-launch website; publish it as described in docs/release.md (\"Pre-launch site\")"
