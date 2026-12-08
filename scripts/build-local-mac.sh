#!/usr/bin/env bash
# Local macOS release build signed with the Developer ID identity (#364).
# An ad-hoc signature changes with every build, so the keychain access list ("Always Allow")
# never matches the next build and macOS asks again. A Developer ID signature keeps the
# designated requirement (bundle id + team) stable across builds.
# Usage: bash scripts/build-local-mac.sh [--install]
# GITOODO_MAC_TARGET=aarch64-apple-darwin pins the target (the release does); macOS builds are
# Apple silicon only (docs/release.md).
set -euo pipefail
cd "$(dirname "$0")/.."

identity="${APPLE_SIGNING_IDENTITY:-}"
if [ -z "$identity" ]; then
  identity="$(security find-identity -v -p codesigning \
    | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -n 1)"
fi
if [ -z "$identity" ]; then
  echo "error: no 'Developer ID Application' identity in the keychain; set APPLE_SIGNING_IDENTITY" >&2
  exit 1
fi

# Bundle the CLI beside the app (#355, #529): the app installs and updates the background
# services from it; without it the services keep running an old copy.
# Cargo and Tauri write to CARGO_TARGET_DIR when set; a bundle read from ./target would be stale.
mac_target="${GITOODO_MAC_TARGET:-}"
if [ -n "$mac_target" ]; then
  app="${CARGO_TARGET_DIR:-target}/$mac_target/release/bundle/macos/Gitoodo.app"
  target_args=(--target "$mac_target")
else
  app="${CARGO_TARGET_DIR:-target}/release/bundle/macos/Gitoodo.app"
  target_args=()
fi
rm -rf "$app"  # never sign, install or package an old bundle left from an earlier build
bash scripts/build-sidecar.sh ${mac_target:+"$mac_target"}
# Secure timestamps are needed for notarization (release-mac.sh requires them). A local install works
# without one, so it does not fail while Apple's timestamp service does not answer.
export GITOODO_SIGN_TIMESTAMP=--timestamp
if [ "${GITOODO_REQUIRE_TIMESTAMP:-0}" != 1 ] && ! curl -s -o /dev/null -m 5 http://timestamp.apple.com/ts01; then
  echo "note: Apple's timestamp service does not answer; this local build is signed without a secure timestamp"
  GITOODO_SIGN_TIMESTAMP=--timestamp=none
fi
# A desktop helper of earlier builds may still lie here; nothing embeds it any more (#995).
rm -rf src-tauri/gen/lcu-agent
# Usage statistics site "Gitoodo App". Signed release builds only; dev
# and test builds have none, so they never record or send. The user's switch still applies at runtime.
# A fork or a build without statistics sets GITOODO_MATOMO_SITE_ID= (empty) to switch them off.
export GITOODO_MATOMO_SITE_ID="${GITOODO_MATOMO_SITE_ID-17}"
# Keychain without prompts (#594): with both Developer ID profiles (docs/permissions.md,
# "Background services") the app gets the shared keychain access group and the CLI is added as the
# service helper with the same group. Without them (forks, fresh clones) the build is as before:
# file-based keychain, the services ask once through the approval fallback.
# The app identifier comes from src-tauri/tauri.conf.json (scripts/check-identifier.py keeps it
# equal to crates/core/src/paths.rs); a profile for another App ID (an old identifier) would make
# macOS kill the signed app at launch, so it is refused here.
identifier="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["identifier"])' src-tauri/tauri.conf.json)"
profile_app_id() { # application identifier a provisioning profile grants
  security cms -D -i "$1" 2>/dev/null >"$profile_tmp" \
    && /usr/libexec/PlistBuddy -c 'Print :Entitlements:com.apple.application-identifier' "$profile_tmp" 2>/dev/null
}
profile_tmp="$(mktemp)"
trap 'rm -f "$profile_tmp"' EXIT
keychain_args=()
service_helper=0
# A worktree has no git-ignored profiles of its own; without them the bundle lacks the service
# helper and launchd refuses the services after install. Take the main checkout's copies.
main_checkout="$(dirname "$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null || echo .)")"
if [ ! -f src-tauri/profiles/service.provisionprofile ] && [ -f "$main_checkout/src-tauri/profiles/service.provisionprofile" ]; then
  mkdir -p src-tauri/profiles
  cp "$main_checkout"/src-tauri/profiles/*.provisionprofile src-tauri/profiles/
  echo "note: provisioning profiles taken from $main_checkout"
fi
if [ "${GITOODO_SERVICE_HELPER:-1}" != 0 ] \
  && [ -f src-tauri/profiles/direct.provisionprofile ] \
  && [ -f src-tauri/profiles/service.provisionprofile ]; then
  granted="$(profile_app_id src-tauri/profiles/direct.provisionprofile || true)"
  case "$granted" in
    *".$identifier") ;;
    *) echo "error: src-tauri/profiles/direct.provisionprofile is for '$granted', not $identifier" >&2; exit 1 ;;
  esac
  keychain_args=(--config src-tauri/tauri.keychain.direct.conf.json)
  service_helper=1
else
  echo "note: no keychain profiles in src-tauri/profiles; building without the service helper"
fi
# The bundler always asks for a secure timestamp. Without the timestamp service it signs ad hoc, and
# mac-service-helper.sh signs the whole bundle with the real identity (inside out) right after.
tauri_identity="$identity"
if [ "$GITOODO_SIGN_TIMESTAMP" != --timestamp ]; then
  [ "$service_helper" = 1 ] || { echo "error: without Apple's timestamp service only builds with the service helper can be signed; try again later" >&2; exit 1; }
  tauri_identity=-
fi
APPLE_SIGNING_IDENTITY="$tauri_identity" npm run tauri build -- --bundles app \
  --config src-tauri/tauri.sidecar.conf.json ${keychain_args[@]+"${keychain_args[@]}"} \
  ${target_args[@]+"${target_args[@]}"}

test -d "$app" || { echo "error: the build produced no bundle at $app" >&2; exit 1; }
if [ "$service_helper" = 1 ]; then
  bash scripts/mac-service-helper.sh "$app" "$identity"
fi
if codesign -dvv "$app" 2>&1 | grep -q '^Signature=adhoc'; then
  echo "error: $app is ad-hoc signed" >&2
  exit 1
fi
codesign --verify --strict "$app"
test -x "$app/Contents/MacOS/gitoodo" || { echo "error: $app lacks the gitoodo CLI" >&2; exit 1; }
# A signature macOS refuses at launch (restricted entitlements without a matching profile) only
# shows when the binary runs: the bundled CLI and the service helper must start (no UI, no services).
if [ "$(uname -m)" = arm64 ]; then
  for bin in "$app/Contents/MacOS/gitoodo" "$app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo"; do
    [ -x "$bin" ] || continue
    "$bin" --version >/dev/null || { echo "error: $bin does not start (exit $?); check its signature and entitlements" >&2; exit 1; }
  done
fi
bundle_id="$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")"
[ "$bundle_id" = "$identifier" ] || { echo "error: $app has bundle id $bundle_id, not $identifier" >&2; exit 1; }
echo "signed: $(codesign -d -r- "$app" 2>&1 | sed -n 's/^designated => //p')"

if [ "${1:-}" = "--install" ]; then
  installed=/Applications/Gitoodo.app
  # The app's own process only (#2068): the background services run the bundled CLI and restart
  # themselves on the new program (`binary_replaced`), so they are left alone here.
  app_exe="$(plutil -extract CFBundleExecutable raw "$installed/Contents/Info.plist" 2>/dev/null \
    || plutil -extract CFBundleExecutable raw "$app/Contents/Info.plist")"
  app_pattern="^$installed/Contents/MacOS/$app_exe( |\$)"
  old_running() { pgrep -f "$app_pattern" >/dev/null; }
  osascript -e 'tell application "Gitoodo" to quit' 2>/dev/null || true
  # Wait until the old instance is really gone (#2068): replacing the bundle under a running app
  # and opening it again only re-activates the old one, which never takes up the new build.
  for _ in $(seq 120); do old_running || break; sleep 0.5; done
  if old_running; then
    echo "note: the old Gitoodo did not quit within 60 s; terminating it"
    pkill -TERM -f "$app_pattern" || true
    for _ in $(seq 10); do old_running || break; sleep 0.5; done
    if old_running; then
      pkill -KILL -f "$app_pattern" || true
      sleep 1
    fi
    if old_running; then
      echo "error: the old Gitoodo ($installed) keeps running; quit it and install again" >&2
      exit 1
    fi
  fi
  rm -rf "$installed"
  ditto "$app" "$installed"
  commit="$(plutil -extract GitoodoCommit raw "$installed/Contents/Info.plist")"
  # The log the app writes its start line to (`paths::log_dir`, `build_identity::init_logging`).
  log="$HOME/Library/Logs/$identifier/gitoodo.log"
  log_size() { if [ -f "$log" ]; then wc -c <"$log" | tr -d ' '; else echo 0; fi; }
  before="$(log_size)"
  for attempt in 1 2 3; do open "$installed" && break; sleep 1; [ "$attempt" = 3 ] && exit 1; done
  # The new build runs once its start line names its commit; a re-activated old instance or an
  # app that does not start writes none.
  started=""
  for _ in $(seq 120); do
    # A rotated log starts again from its beginning.
    from=$((before + 1))
    [ "$(log_size)" -lt "$before" ] && from=1
    started="$(tail -c "+$from" "$log" 2>/dev/null \
      | sed -n 's/.*"event":"app_start".*"commit":"\([^"]*\)".*/\1/p' | tail -n 1)"
    [ -n "$started" ] && break
    sleep 0.5
  done
  if [ -z "$started" ]; then
    echo "error: Gitoodo wrote no start line to $log within 60 s; the installed build ($commit) may not run" >&2
    exit 1
  fi
  # Either may be the short form of the other; a build without Git metadata names none.
  if [ -n "$commit" ]; then
    case "$commit" in
      "$started"*) ;;
      *)
        case "$started" in
          "$commit"*) ;;
          *) echo "error: the running Gitoodo reports commit $started, not the installed $commit" >&2; exit 1 ;;
        esac
        ;;
    esac
  fi
  echo "installed: $commit (running)"
fi
