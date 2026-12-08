#!/usr/bin/env bash
# Rebuilds the website with the docs for a release (#745): the docs version badge shows the release
# tag instead of "dev", every page is generated from the tagged sources, and the build fails on a
# broken link or anchor. It is the public build (`--production`): it posts the contact form as the
# live sender and refuses a site/releases.json without a release, so the published page always
# offers the installers. site/dist carries the CNAME of the custom domain gitoodo.com (checked by
# `npm run site:links`). The result is site/dist, ready for the Pages upload described in
# docs/release.md. This script publishes nothing.
#
# Usage: bash scripts/release-site.sh [vX.Y.Z]
#   Without an argument it takes the v* tag at HEAD. The tag must point at HEAD, so the docs are
#   built from exactly the released sources.
#   GITOODO_SITE_RELEASES=<releases.json of the release> (written by scripts/release-manifest.py)
#   turns the download buttons on: the build reads the installers from it (site/releases.json is
#   restored afterwards) and site/dist serves it as releases.json. Without it the checked-in
#   site/releases.json must name the release; `{ "release": null }` fails the public build.
set -euo pipefail
cd "$(dirname "$0")/.."

tag="${1:-}"
if [ -z "$tag" ]; then
  tag="$(git describe --tags --exact-match --match 'v*' HEAD 2>/dev/null || true)"
fi
[ -n "$tag" ] || { echo "error: no v* tag at HEAD; tag the release first or pass the tag" >&2; exit 1; }
case "$tag" in
  v[0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "error: '$tag' is not a release tag like v1.2.3" >&2; exit 1 ;;
esac
tagged="$(git rev-parse -q --verify "refs/tags/$tag^{commit}" || true)"
[ -n "$tagged" ] || { echo "error: tag $tag does not exist" >&2; exit 1; }
[ "$tagged" = "$(git rev-parse HEAD)" ] || {
  echo "error: $tag is not HEAD; check out the tag before building its docs" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || {
  echo "error: the work tree has changes; the docs must match the tag" >&2; exit 1; }

# The release's installers for the download buttons (docs/release.md, "releases.json"): the site
# reads the short form { "release": { version, page, mac, windows } }.
releases="${GITOODO_SITE_RELEASES:-}"
if [ -n "$releases" ]; then
  [ -f "$releases" ] || { echo "error: GITOODO_SITE_RELEASES: $releases not found" >&2; exit 1; }
  trap 'git checkout -q -- site/releases.json' EXIT
  python3 -I - "$releases" "$tag" site/releases.json <<'PY'
import json, sys
m = json.load(open(sys.argv[1]))
if "v" + m["version"] != sys.argv[2]:
    sys.exit(f"error: {sys.argv[1]} is for {m['version']}, not {sys.argv[2]}")
# "signed" decides whether the page offers the PowerShell line and drops the SmartScreen hint
# (site/src/release.ts); without it a signed installer would read as unsigned.
pick = lambda d: {"url": d["url"], "size": d["size"], "sha256": d["sha256"],
                  "signed": d.get("signed") is True}
release = {"version": m["version"], "page": m["releaseUrl"],
           "mac": pick(m["downloads"]["mac"]), "windows": pick(m["downloads"]["windows"])}
open(sys.argv[3], "w").write(json.dumps({"release": release}, indent=2) + "\n")
PY
fi

# The live site: the contact form posts as the production sender (site/src/contact.ts).
GITOODO_DOCS_VERSION="$tag" npm run site:build:production
npm run site:links
[ -z "$releases" ] || cp "$releases" site/dist/releases.json

grep -q "<meta name=\"docs-version\" content=\"$tag\">" site/dist/docs/index.html || {
  echo "error: site/dist/docs does not carry version $tag" >&2; exit 1; }
echo "site/dist holds the website and the docs of $tag; publish it as described in docs/release.md"
