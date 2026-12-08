#!/usr/bin/env bash
# Adds the service helper to a signed Gitoodo.app (#594, docs/permissions.md "Background
# services") and seals the app again:
#   Gitoodo.app/Contents/Helpers/GitoodoService.app
#     Contents/Info.plist               src-tauri/macos/GitoodoService.Info.plist, app version
#     Contents/MacOS/gitoodo            the bundled CLI, signed as <app identifier>.service
#     Contents/embedded.provisionprofile  src-tauri/profiles/service.provisionprofile
# The helper claims the app's keychain access group (Entitlements.service.plist), so the
# background services read the tokens from the data protection keychain without any prompt. A bare
# executable cannot embed the profile that authorizes the group; an app-like bundle can (Apple:
# "Signing a daemon with a restricted entitlement"). The app itself must be built with the keychain
# overlay (src-tauri/tauri.keychain.direct.conf.json), which build-local-mac.sh does when both
# profiles exist.
# The login items the app registers (Contents/Library/LaunchAgents, SMAppService, macOS 13+) then
# run the helper inside the bundle: their BundleProgram is switched to it before the app is sealed.
# Usage: bash scripts/mac-service-helper.sh <Gitoodo.app> <signing identity>
set -euo pipefail
cd "$(dirname "$0")/.."

app="${1:?usage: mac-service-helper.sh <Gitoodo.app> <identity>}"
identity="${2:?usage: mac-service-helper.sh <Gitoodo.app> <identity>}"
profile="src-tauri/profiles/service.provisionprofile"
app_entitlements="src-tauri/Entitlements.direct.keychain.plist"
helper_entitlements="src-tauri/Entitlements.service.plist"
helper_info="src-tauri/macos/GitoodoService.Info.plist"
# The identifiers come from the checked files (scripts/check-identifier.py keeps them equal to
# crates/core/src/paths.rs), never from a literal here.
pb() { /usr/libexec/PlistBuddy -c "Print :$1" "$2" 2>/dev/null; } # keys with dots need PlistBuddy
helper_id="$(pb CFBundleIdentifier "$helper_info")"

fail() { echo "error: $*" >&2; exit 1; }
[ -f "$profile" ] || fail "$profile missing (docs/permissions.md, \"Background services\")"
[ -x "$app/Contents/MacOS/gitoodo" ] || fail "$app lacks the gitoodo CLI"
[ -f "$app/Contents/embedded.provisionprofile" ] \
  || fail "$app has no keychain profile; build it with src-tauri/tauri.keychain.direct.conf.json"

# The profile must authorize exactly what the helper claims, or macOS kills it at launch.
profile_plist="$(mktemp)"
trap 'rm -f "$profile_plist"' EXIT
security cms -D -i "$profile" >"$profile_plist" 2>/dev/null || fail "$profile is not a provisioning profile"
# plutil reads a dot in a key as a path separator ("No value at key path
# com.apple.application-identifier"), so the entitlement keys are read with PlistBuddy.
claimed="$(pb com.apple.application-identifier "$helper_entitlements")" \
  || fail "$helper_entitlements has no com.apple.application-identifier"
granted="$(pb Entitlements:com.apple.application-identifier "$profile_plist")" \
  || fail "$profile has no application identifier"
[ "$claimed" = "$granted" ] || fail "$profile is for $granted, the helper claims $claimed"
team="$(pb com.apple.developer.team-identifier "$helper_entitlements")"
[ "$claimed" = "$team.$helper_id" ] || fail "the helper claims $claimed, its Info.plist says $helper_id"
group="$(pb keychain-access-groups:0 "$helper_entitlements")"
app_group="$(pb keychain-access-groups:0 "$app_entitlements")"
[ "$group" = "$app_group" ] || fail "helper group $group differs from the app's $app_group"
expires="$(plutil -extract ExpirationDate raw -o - "$profile_plist")"
echo "service profile: $granted, expires $expires"

helper="$app/Contents/Helpers/GitoodoService.app"
version="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
rm -rf "$helper"
mkdir -p "$helper/Contents/MacOS"
sed "s/@VERSION@/$version/g" "$helper_info" >"$helper/Contents/Info.plist"
plutil -lint "$helper/Contents/Info.plist" >/dev/null
cp "$app/Contents/MacOS/gitoodo" "$helper/Contents/MacOS/gitoodo"
# A fixed LC_UUID (#2681): macOS ties the local-network permission to the Mach-O UUID and, on every
# install or update of a bundle, keeps only the UUID of the registered one for its bundle id. With a
# UUID derived from the helper's bundle id, the host copies of older builds keep their network. Set
# before signing; only the helper gets it, the bundled CLI and the app keep their real UUID.
python3 -I scripts/macho-fixed-uuid.py "$helper/Contents/MacOS/gitoodo" "$helper_id"
cp "$profile" "$helper/Contents/embedded.provisionprofile"

# The login items run the helper instead of the bare CLI (the plists ship with the sidecar build).
helper_program="Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo"
for agent in "$app"/Contents/Library/LaunchAgents/*.plist; do
  [ -f "$agent" ] || continue
  plutil -replace BundleProgram -string "$helper_program" "$agent"
  plutil -lint "$agent" >/dev/null
  echo "login item: $(basename "$agent") runs $helper_program"
done

# Inside out: the helper first, then the bare CLI, then the app, whose seal covers the new nested
# code. The bundled CLI (Contents/MacOS/gitoodo, the terminal command and what the app starts)
# must carry no entitlements: the bundler signs it with the app's restricted ones
# (application-identifier, keychain group), which no profile authorizes for a second executable,
# so macOS would kill it at launch. Only the helper above reads the shared keychain group.
codesign --force --sign "$identity" --options runtime "${GITOODO_SIGN_TIMESTAMP:---timestamp}" \
  --identifier "$helper_id" --entitlements "$helper_entitlements" "$helper"
codesign --force --sign "$identity" --options runtime "${GITOODO_SIGN_TIMESTAMP:---timestamp}" \
  --identifier gitoodo "$app/Contents/MacOS/gitoodo"
codesign --force --sign "$identity" --options runtime "${GITOODO_SIGN_TIMESTAMP:---timestamp}" \
  --entitlements "$app_entitlements" "$app"
codesign --verify --strict --deep "$app"
codesign -d --entitlements - --xml "$helper" 2>/dev/null | grep -q "$group" \
  || fail "the signed helper does not carry $group"
signed_id="$(codesign -dv "$helper" 2>&1 | sed -n 's/^Identifier=//p')"
[ "$signed_id" = "$helper_id" ] || fail "the helper is signed as '$signed_id', not $helper_id"
if codesign -d --entitlements - --xml "$app/Contents/MacOS/gitoodo" 2>/dev/null | grep -q application-identifier; then
  fail "the bundled CLI still claims restricted entitlements"
fi
helper_uuids="$(xcrun dwarfdump --uuid "$helper/Contents/MacOS/gitoodo" | sed -n 's/^UUID: \([0-9A-F-]*\) .*/\1/p')"
cli_uuids="$(xcrun dwarfdump --uuid "$app/Contents/MacOS/gitoodo" | sed -n 's/^UUID: \([0-9A-F-]*\) .*/\1/p')"
[ -n "$helper_uuids" ] || fail "the helper has no Mach-O UUID"
[ "$helper_uuids" != "$cli_uuids" ] || fail "the helper still has the UUID of the bundled CLI"
echo "service helper: $helper ($group), Mach-O UUID $(echo $helper_uuids)"
