#!/usr/bin/env bash
# Installs or updates Gitoodo on macOS (Apple silicon) in one step (#562):
#   curl -fsSL https://gitoodo.com/install.sh | bash
# Downloads the signed and notarized release, checks its SHA-256, installs the app to
# /Applications (or ~/Applications when /Applications is not writable), links the `gitoodo`
# command into ~/.local/bin and opens the app. Running it again updates in place; settings,
# accounts, tokens and services stay. No admin rights, no sudo.
#
# Environment:
#   GITOODO_RELEASE_URL  base URL that holds Gitoodo-macos-arm64.zip and its .sha256
#                        (default: the latest GitHub release; https only, redirects too)
#   GITOODO_ARCHIVE      local zip instead of a download (its .sha256 must lie beside it)
#   GITOODO_APP_DIR      install folder for Gitoodo.app (default: see above)
#   GITOODO_BIN_DIR      folder for the `gitoodo` link (default: ~/.local/bin)
#   GITOODO_NO_OPEN=1    do not open the app afterwards
#   GITOODO_VERIFY_ONLY=1 (or --verify-only) download and check everything (checksum, signature,
#                        Gatekeeper, version), install nothing; the release checks use it

# Piped into `sh` instead of `bash`: macOS's sh is bash in POSIX mode, which lacks what this
# script uses; switch that off, and stop with the right command under any other shell.
if [ -z "${BASH_VERSION:-}" ]; then
  echo "gitoodo: run this with bash: curl -fsSL https://gitoodo.com/install.sh | bash" >&2
  exit 1
fi
set +o posix
set -euo pipefail
[ "${1:-}" != "--verify-only" ] || GITOODO_VERIFY_ONLY=1

asset="Gitoodo-macos-arm64.zip"
release_url="${GITOODO_RELEASE_URL:-https://github.com/silvio-l/gitoodo/releases/latest/download}"
release_url="${release_url%/}"
bin_dir="${GITOODO_BIN_DIR:-$HOME/.local/bin}"
identifier="de.gitoodo.app" # crates/core/src/paths.rs (scripts/check-identifier.py checks it)
# Gitoodo 0.1.x (#595): its app may be the running one, and the new app moves its folder.
legacy_identifier="online.lindstedt.gitoodo"
team_id="Q7V3X27S2U"

say() { printf 'gitoodo: %s\n' "$*"; }
fail() { printf 'gitoodo: error: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Darwin" ] || fail "this installer is for macOS; see the README for other systems"
# sysctl, not uname -m: a Terminal running under Rosetta reports x86_64 on Apple silicon too.
[ "$(sysctl -in hw.optional.arm64 2>/dev/null)" = "1" ] || fail "Gitoodo needs a Mac with Apple silicon"
[ "$(id -u)" != "0" ] || fail "run the installer as your own user, not with sudo"

if [ -n "${GITOODO_APP_DIR:-}" ]; then
  app_dir="$GITOODO_APP_DIR"
elif [ -w /Applications ]; then
  app_dir="/Applications"
else
  app_dir="$HOME/Applications"
fi
app="$app_dir/Gitoodo.app"

work="$(mktemp -d "${TMPDIR:-/tmp}/gitoodo-install.XXXXXX")"
trap 'rm -rf "$work"' EXIT

if [ -n "${GITOODO_ARCHIVE:-}" ]; then
  [ -f "$GITOODO_ARCHIVE" ] || fail "archive not found: $GITOODO_ARCHIVE"
  [ -f "$GITOODO_ARCHIVE.sha256" ] || fail "checksum not found: $GITOODO_ARCHIVE.sha256"
  cp "$GITOODO_ARCHIVE" "$work/$asset"
  cp "$GITOODO_ARCHIVE.sha256" "$work/$asset.sha256"
else
  say "downloading $release_url/$asset"
  # https only, redirects included (GitHub hands the asset over to its download host)
  curl -fL --proto '=https' --proto-redir '=https' --retry 3 --progress-bar -o "$work/$asset" "$release_url/$asset" \
    || fail "download failed"
  curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 -o "$work/$asset.sha256" "$release_url/$asset.sha256" \
    || fail "checksum download failed"
fi

expected="$(awk '{print $1; exit}' "$work/$asset.sha256")"
actual="$(shasum -a 256 "$work/$asset" | awk '{print $1}')"
[ -n "$expected" ] && [ "$expected" = "$actual" ] || fail "checksum mismatch, nothing was installed"
say "checksum ok"

mkdir "$work/unpacked"
ditto -x -k "$work/$asset" "$work/unpacked"
new="$work/unpacked/Gitoodo.app"
[ -d "$new" ] || fail "the archive holds no Gitoodo.app"

# Trust: Developer ID of the Gitoodo team, notarized (Gatekeeper accepts it without a prompt).
codesign --verify --deep --strict "$new" 2>/dev/null || fail "the app signature is invalid"
# The requirement is checked by codesign against the signature, not read from the app's own
# designated requirement, which the app's signer chooses.
codesign --verify --deep --strict \
  -R="anchor apple generic and identifier \"$identifier\" and certificate leaf[subject.OU] = \"$team_id\"" "$new" \
  2>/dev/null || fail "the app is not signed by the Gitoodo developer"
spctl --assess --type execute "$new" 2>/dev/null || fail "Gatekeeper rejects the app (not notarized)"
version="$(plutil -extract CFBundleShortVersionString raw "$new/Contents/Info.plist")"
if [ "${GITOODO_VERIFY_ONLY:-}" = "1" ]; then
  say "verified Gitoodo $version (checksum, Developer ID signature, Gatekeeper); nothing was installed"
  exit 0
fi

# Replace a running copy: quit it, wait until it is gone, swap the bundle.
was_running=0
if pgrep -f "$app/Contents/MacOS/gitoodo-app" >/dev/null 2>&1; then
  was_running=1
  say "closing the running Gitoodo"
  for id in "$identifier" "$legacy_identifier"; do
    osascript -e "tell application id \"$id\" to quit" >/dev/null 2>&1 || true
  done
  for _ in $(seq 20); do pgrep -f "$app/Contents/MacOS/gitoodo-app" >/dev/null 2>&1 || break; sleep 0.5; done
  pkill -f "$app/Contents/MacOS/gitoodo-app" 2>/dev/null || true
fi
# A classifier or dispatcher the old app started stops with it (#600); one left by an older
# version, which did not watch its parent yet, is stopped here so it cannot keep the old binary.
# That covers the plain CLI and the service helper in the bundle (Contents/Helpers, #594). The
# background services are login items of the app (macOS 13+) and are restarted on the new bundle
# below; older installs run their own copy in Application Support/bin, which the app moves to
# login items on its next start.
pkill -f "$app/Contents/(MacOS/gitoodo|Helpers/GitoodoService\.app/Contents/MacOS/gitoodo) (classifier|dispatcher)" 2>/dev/null || true

mkdir -p "$app_dir"
if [ -d "$app" ]; then
  mv "$app" "$work/previous.app" || fail "cannot replace $app"
fi
if ! ditto "$new" "$app"; then
  [ -d "$work/previous.app" ] && mv "$work/previous.app" "$app"
  fail "cannot write $app"
fi
# A browser download would carry the quarantine flag; curl sets none, but a copied zip might.
xattr -dr com.apple.quarantine "$app" 2>/dev/null || true
say "installed Gitoodo $version to $app"

# The command line: a link to the CLI inside the bundle, so updates replace it as well.
mkdir -p "$bin_dir"
ln -sfn "$app/Contents/MacOS/gitoodo" "$bin_dir/gitoodo"
say "linked $bin_dir/gitoodo"

# Record what was installed where, for uninstall.sh. Into the former identifier's folder while
# only that exists: the app moves it as a whole on its first start, a second folder would leave
# the old one behind.
state="$HOME/Library/Application Support/$identifier"
legacy_state="$HOME/Library/Application Support/$legacy_identifier"
[ ! -d "$state" ] && [ -d "$legacy_state" ] && state="$legacy_state"
mkdir -p "$state"
printf '{"app":"%s","link":"%s","version":"%s"}\n' "$app" "$bin_dir/gitoodo" "$version" \
  >"$state/install.json"

# Background services registered as login items of the app run the program inside the bundle:
# restart them on the new one (launchd knows them by label; their command line names no path).
# The app checks the same on launch, and moves services of older installs to login items (#594).
uid="$(id -u)"
for label in "$identifier.daemon" "$identifier.dispatcher"; do
  if launchctl print "gui/$uid/$label" 2>/dev/null | grep -q "managed_by = com.apple.xpc.ServiceManagement"; then
    launchctl kickstart -k "gui/$uid/$label" >/dev/null 2>&1 && say "restarted $label"
  fi
done
if [ "${GITOODO_NO_OPEN:-}" != "1" ]; then
  open "$app" || say "open Gitoodo from $app_dir"
fi

case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *) say "add $bin_dir to your PATH to use the gitoodo command, e.g.:"
     say "  echo 'export PATH=\"$bin_dir:\$PATH\"' >> ~/.zshrc" ;;
esac
if [ "${GITOODO_NO_OPEN:-}" = "1" ]; then
  say "done. Open Gitoodo from $app_dir when you are ready."
elif [ "$was_running" = 1 ]; then
  say "updated; Gitoodo restarted"
else
  say "done. Gitoodo is in the menu bar; open Settings to add an account or set up the orchestrator."
fi
say "remove it again with: curl -fsSL https://gitoodo.com/uninstall.sh | bash"
