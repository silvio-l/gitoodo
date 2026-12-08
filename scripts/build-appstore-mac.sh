#!/usr/bin/env bash
# Builds the Mac App Store submission (docs/release.md, "Releasing with fastlane"): the `store`
# variant (sandboxed, no bundled CLI, no single-instance plugin, SMAppService autostart) for Apple
# silicon, signed with the "Apple Distribution" identity and the App Store profile, wrapped into an
# installer package signed for upload.
#
# Usage: bash scripts/build-appstore-mac.sh [OUT.pkg]
#   default OUT: ${CARGO_TARGET_DIR:-target}/appstore/Gitoodo-<version>-mac-app-store.pkg
# Environment:
#   SHIP_MAS_APP_IDENTITY        app signing identity (default "Apple Distribution")
#   SHIP_MAS_INSTALLER_IDENTITY  pkg signing identity (default "3rd Party Mac Developer Installer")
#   GITOODO_MATOMO_SITE_ID       usage statistics site (default 17; empty switches them off)
# Needs src-tauri/profiles/appstore.provisionprofile for the app's bundle identifier.
# Not notarized: App Store builds are signed and reviewed by Apple. Uploading is a separate step
# (fastlane `mac store upload:true`, or Transporter).
set -euo pipefail
cd "$(dirname "$0")/.."

target="aarch64-apple-darwin"
out="${CARGO_TARGET_DIR:-target}"
app_identity="${SHIP_MAS_APP_IDENTITY:-Apple Distribution}"
installer_identity="${SHIP_MAS_INSTALLER_IDENTITY:-3rd Party Mac Developer Installer}"
version="$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["version"])' src-tauri/tauri.conf.json)"
bundle_id="$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["identifier"])' src-tauri/tauri.conf.json)"
pkg="${1:-$out/appstore/Gitoodo-$version-mac-app-store.pkg}"

profile="src-tauri/profiles/appstore.provisionprofile"
[ -f "$profile" ] || { echo "error: $profile missing (App Store profile for $bundle_id)" >&2; exit 1; }
# The profile must belong to this app (a profile of the old identifier would be rejected on upload).
profile_app="$(security cms -D -i "$profile" 2>/dev/null | python3 -I -c 'import plistlib, sys
print(plistlib.loads(sys.stdin.buffer.read())["Entitlements"]["com.apple.application-identifier"].split(".", 1)[1])' \
  2>/dev/null || true)"
[ "$profile_app" = "$bundle_id" ] || {
  echo "error: $profile is for '$profile_app', the app is '$bundle_id'" >&2; exit 1; }
for id in "$app_identity" "$installer_identity"; do
  security find-identity -v | grep -qF "\"$id" || {
    echo "error: no signing identity '$id' in the keychain" >&2; exit 1; }
done
rustup target list --installed | grep -qx "$target" || {
  echo "error: Rust target $target missing; run: rustup target add $target" >&2; exit 1; }

# No notarization key in the build: the store signs and reviews.
env -u APPLE_API_KEY -u APPLE_API_ISSUER -u APPLE_API_KEY_PATH \
  APPLE_SIGNING_IDENTITY="$app_identity" GITOODO_MATOMO_SITE_ID="${GITOODO_MATOMO_SITE_ID-17}" \
  npm run tauri build -- --features store --config src-tauri/tauri.appstore.conf.json \
  --config src-tauri/tauri.keychain.appstore.conf.json --target "$target" --bundles app

app="$out/$target/release/bundle/macos/Gitoodo.app"
[ "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" = "$version" ] \
  || { echo "error: $app is not $version" >&2; exit 1; }
for bin in "$app"/Contents/MacOS/*; do
  [ "$(lipo -archs "$bin")" = "arm64" ] || { echo "error: $bin is not arm64 only" >&2; exit 1; }
done
codesign --verify --deep --strict "$app"
mkdir -p "$(dirname "$pkg")"
productbuild --component "$app" /Applications --sign "$installer_identity" "$pkg"
pkgutil --check-signature "$pkg"
echo "App Store package: $pkg"
