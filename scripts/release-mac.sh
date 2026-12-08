#!/usr/bin/env bash
# Builds the macOS release (docs/release.md): the Developer ID build for Apple silicon (arm64
# only, no Intel code) with the bundled CLI, notarized and stapled, packaged as
#   Gitoodo-<version>-macos-arm64.dmg   disk image with an Applications link (download button)
#   Gitoodo-macos-arm64.zip             the same app for install.sh (#562)
#   gitoodo-aarch64-apple-darwin        the CLI alone, for remote machines (#441)
# each with its .sha256, plus the one-line installers and uninstallers (install.sh, uninstall.sh
# for macOS, install.ps1, uninstall.ps1 for Windows, #564). Everything lands in
# target/release/dist/; scripts/release-manifest.py then writes releases.json there.
#
# Notarization uses an App Store Connect API key:
#   APPLE_API_KEY       key id
#   APPLE_API_ISSUER    issuer id
#   APPLE_API_KEY_PATH  path to AuthKey_<id>.p8 (default: ~/.appstoreconnect/private_keys/)
# Without both variables, ASC_KEY_ID and ASC_ISSUER_ID are read from ~/.appstoreconnect/asc_config
# (APPLE_ASC_CONFIG overrides the path), the convention of fastlane-style setups.
# Signing uses the "Developer ID Application" identity in the keychain (APPLE_SIGNING_IDENTITY
# picks one). The disk image layout needs Python 3 (dmgbuild is installed into a local venv).
# Usage: bash scripts/release-mac.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# Without APPLE_API_KEY and APPLE_API_ISSUER in the environment, both come from the local App Store
# Connect config (ASC_KEY_ID=, ASC_ISSUER_ID= lines; APPLE_ASC_CONFIG overrides the path). The file is
# read, never sourced, and its values are never printed; the environment always wins.
asc_config="${APPLE_ASC_CONFIG:-$HOME/.appstoreconnect/asc_config}"
asc_value() { # <name>: value of the first <name>=... line in $asc_config, quotes stripped
  sed -n "s/^[[:space:]]*\(export[[:space:]][[:space:]]*\)\{0,1\}$1[[:space:]]*=[[:space:]]*//p" "$asc_config" \
    | head -n 1 | sed -e 's/[[:space:]]*$//' -e 's/^["'\'']//' -e 's/["'\'']$//'
}
key_id="${APPLE_API_KEY:-}"
issuer="${APPLE_API_ISSUER:-}"
if [ -z "$key_id" ] && [ -z "$issuer" ] && [ -f "$asc_config" ]; then
  key_id="$(asc_value ASC_KEY_ID)"
  issuer="$(asc_value ASC_ISSUER_ID)"
  echo "notarization key: read from $asc_config"
fi
[ -n "$key_id" ] && [ -n "$issuer" ] || {
  echo "error: set APPLE_API_KEY and APPLE_API_ISSUER (or ASC_KEY_ID and ASC_ISSUER_ID in $asc_config) for notarization" >&2; exit 1; }
key_path="${APPLE_API_KEY_PATH:-$HOME/.appstoreconnect/private_keys/AuthKey_$key_id.p8}"
[ -f "$key_path" ] || { echo "error: API key not found: $key_path" >&2; exit 1; }
target="aarch64-apple-darwin"
rustup target list --installed | grep -qx "$target" || {
  echo "error: Rust target $target missing; run: rustup target add $target" >&2; exit 1; }
identity="${APPLE_SIGNING_IDENTITY:-}"
if [ -z "$identity" ]; then
  identity="$(security find-identity -v -p codesigning \
    | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -n 1)"
fi
[ -n "$identity" ] || { echo "error: no 'Developer ID Application' identity" >&2; exit 1; }

notarize() { # file
  xcrun notarytool submit "$1" --key "$key_path" --key-id "$key_id" --issuer "$issuer" --wait \
    | tee /dev/stderr | grep 'status: Accepted' >/dev/null || {
    echo "error: notarization of $(basename "$1") was not accepted (see notarytool log)" >&2; exit 1; }
}

# Build and sign; notarization happens below, once, on the final bundle.
env -u APPLE_API_KEY -u APPLE_API_ISSUER -u APPLE_API_KEY_PATH \
  APPLE_SIGNING_IDENTITY="$identity" GITOODO_MAC_TARGET="$target" GITOODO_REQUIRE_TIMESTAMP=1 \
    bash scripts/build-local-mac.sh

out="${CARGO_TARGET_DIR:-target}"
app="$out/$target/release/bundle/macos/Gitoodo.app"
dist="$out/release/dist"
# Refuse a bundle from another commit (a stale build or a dirty work tree) before notarizing it.
commit="$(plutil -extract GitoodoCommit raw "$app/Contents/Info.plist" 2>/dev/null || true)"
head="$(git rev-parse HEAD)"
if [ -z "$commit" ] || [ "${head#"$commit"}" = "$head" ]; then
  echo "error: bundle commit '$commit' is not HEAD $head" >&2; exit 1
fi
for bin in "$app"/Contents/MacOS/*; do
  [ "$(lipo -archs "$bin")" = "arm64" ] || {
    echo "error: $bin is not arm64 only ($(lipo -archs "$bin"))" >&2; exit 1; }
done
if [ ! -x "$app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo" ]; then
  echo "warning: no service helper; the services will need the one-time keychain approval (#594)" >&2
fi
version="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
dmg="Gitoodo-$version-macos-arm64.dmg"
zip="Gitoodo-macos-arm64.zip"
rm -rf "$dist"
mkdir -p "$dist"

# The CLI alone for remote machines (#441): signed like the app, notarized in the same submission.
cli="gitoodo-$target"
cp "$out/$target/release/gitoodo" "$dist/$cli"
codesign --force --sign "$identity" --options runtime --timestamp "$dist/$cli"

echo "notarizing the app and the CLI (this takes a few minutes)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/notarize/Gitoodo.app"
cp "$dist/$cli" "$stage/notarize/"
ditto -c -k "$stage/notarize" "$stage/notarize.zip"
notarize "$stage/notarize.zip"
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose "$app"

ditto -c -k --keepParent "$app" "$dist/$zip"

echo "building the disk image"
bash scripts/dmg/build-dmg.sh "$app" "$dist/$dmg"
codesign --force --sign "$identity" --timestamp "$dist/$dmg"
echo "notarizing the disk image"
notarize "$dist/$dmg"
xcrun stapler staple "$dist/$dmg"
xcrun stapler validate "$dist/$dmg"
spctl --assess --type open --context context:primary-signature --verbose "$dist/$dmg"

for f in "$dmg" "$zip" "$cli"; do
  (cd "$dist" && shasum -a 256 "$f" >"$f.sha256")
done
cp scripts/install.sh scripts/uninstall.sh scripts/install.ps1 scripts/uninstall.ps1 "$dist/"
python3 scripts/release-manifest.py "$dist"
echo "release $version in $dist:"
ls -l "$dist"

# The website and its docs for this release (#745, docs/release.md): rebuilt from the tag with the
# version badge, link-checked; publishing site/dist stays a separate step.
# The public site build needs both installers for its download buttons (site/src/release.ts); a
# Mac-only dist waits for the Windows setup and the site phase of scripts/ship.sh.
both="$(python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1]))["downloads"]; print("yes" if "mac" in d and "windows" in d else "no")' "$dist/releases.json")"
if [ "$(git describe --tags --exact-match --match "v$version" HEAD 2>/dev/null || true)" != "v$version" ]; then
  echo "note: HEAD is not tagged v$version; after tagging, run: GITOODO_SITE_RELEASES=$dist/releases.json bash scripts/release-site.sh v$version"
elif [ "$both" = "yes" ]; then
  GITOODO_SITE_RELEASES="$dist/releases.json" bash scripts/release-site.sh "v$version"
else
  echo "note: $dist/releases.json has no Windows installer yet; the site is built in the site phase of scripts/ship.sh"
fi
