#!/usr/bin/env bash
# Repository gates: formatting, lints, tests and build of the Rust workspace and the frontend.
# GATES_FULL=1 makes a missing toolchain fail the gate; without it, missing toolchains are skipped
# (for runners that only run the cheap checks, e.g. a gate without Rust/Node).
# GATES_ONLY=node,rust (either or both) runs only those gates and fails on any missing tool (a
# local run after the cheap repo checks of gate/nas).
# GATES_SKIP=node,rust leaves those groups out even when their toolchain is installed (gate/nas: its
# job image may carry cargo and npm for other repositories, but gitoodo's builds do not fit that runner).
# GATES_ONLY=mobile builds the phone app for both stores, unsigned (Android AAB everywhere, the
# iOS IPA on macOS only); GATES_ONLY=android or GATES_ONLY=ios builds one of them, and a chosen ios
# fails off macOS. They run only when chosen: both in the gates phase of the release
# (scripts/ship.sh; docs/mobile.md "Release").
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
full="${GATES_FULL:-0}"
only="${GATES_ONLY:-}"
skip_groups="${GATES_SKIP:-}"
for group in ${only//,/ } ${skip_groups//,/ }; do
  case "$group" in node | rust | mobile | android | ios) ;; *) echo "GATES_ONLY/GATES_SKIP: unknown group '$group' (node, rust, mobile, android, ios)" >&2; exit 2 ;; esac
done
# A chosen group runs completely: a missing tool is a broken runner, never a skipped gate.
[ -z "$only" ] || full=1
want() {
  [[ ",$skip_groups," == *",$1,"* ]] && return 1
  [ -z "$only" ] || [[ ",$only," == *",$1,"* ]]
}
[ -d "$HOME/.cargo/bin" ] && PATH="$PATH:$HOME/.cargo/bin"

timings=()
cur_title=""
cur_start=$SECONDS
section() {
  if [ -n "$cur_title" ]; then
    timings+=("$(printf '%5ss  %s' $((SECONDS - cur_start)) "$cur_title")")
  fi
  cur_title="${1:-}"
  cur_start=$SECONDS
  [ -z "$cur_title" ] || echo "== $cur_title"
}
gates_start=$SECONDS

# Every skipped gate is named again at the end, so a partial run never reads as a full one.
skipped=()
need() {
  if command -v "$1" >/dev/null 2>&1; then return 0; fi
  if [ "$full" = 1 ]; then echo "missing tool: $1 (the full gate requires it, see README)" >&2; exit 1; fi
  echo "SKIPPED: $1 not installed; run \`GATES_FULL=1 bash scripts/ci-gates.sh\` locally"
  skipped+=("$1"); return 1
}

# Room for the Rust build first (#1410): too little stops here with a clear message instead of a
# "No space left on device" in the middle of the run.
if want rust && command -v cargo >/dev/null 2>&1; then
  section "disk: room for the Rust build"
  bash scripts/gate-disk-room.sh "${CARGO_TARGET_DIR:-target}"
fi

if [ -z "$only" ]; then
  section "branches: no fixed branch names in product code (#2716)"
  python3 -I scripts/check-branch-literals.py

  section "identifier: one app identifier, none from a person's name (#595)"
  python3 -I scripts/check-identifier.py

  section "typos: spelling"
  if need typos; then typos; fi

  section "scripts: uninstall --keep-repos (macOS only, temp HOME)"
  bash scripts/uninstall-keep-repos.test.sh

  if [ "$(uname)" = Darwin ]; then
    section "scripts: fixed Mach-O UUID of the macOS service helper (#2681)"
    python3 -I scripts/macho-fixed-uuid.test.py
  fi

  section "scripts: release notes fit GitHub's limit"
  python3 -I scripts/release-check.test.py

  section "scripts: disk room check before the Rust gates"
  bash scripts/gate-disk-room.test.sh

  section "scripts: mutation test wrapper (fake tools, temp PATH)"
  bash scripts/mutants.test.sh

  section "scripts: Homebrew cask and winget manifests from releases.json"
  bash scripts/package-managers.test.sh

  # The internal release script (docs/release.md "Ship") with fake tools; not in the public tree.
  if [ -f scripts/ship.test.sh ]; then
    section "scripts: ship.sh phases, resume and refusals (macOS only, fake tools)"
    bash scripts/ship.test.sh
  fi

  # The Windows installer checks and uninstall.ps1 -KeepRepos (#564): Windows PowerShell on Windows,
  # otherwise pwsh when installed (the PATH checks need Windows and are skipped there).
  ps=""
  if command -v powershell.exe >/dev/null 2>&1; then ps=powershell.exe; elif command -v pwsh >/dev/null 2>&1; then ps=pwsh; fi
  if [ -n "$ps" ]; then
    section "scripts: install.ps1 checks and uninstall.ps1 -KeepRepos ($ps, temp profile)"
    "$ps" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File scripts/install-windows.test.ps1
    "$ps" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File scripts/uninstall-windows.test.ps1
  else
    echo "skip: no PowerShell for the Windows installer tests"
  fi
fi

# The frontend first: the app crate embeds its build (tauri.conf.json frontendDist).
if want node && need npm; then
  section "frontend: install"
  # A single registry read timed out on the lab guest once (#1553): retried, never skipped.
  for attempt in 1 2 3; do
    if npm ci --no-audit --no-fund --fetch-retries=5; then break; fi
    if [ "$attempt" = 3 ]; then echo "npm ci failed 3 times" >&2; exit 1; fi
    sleep 30
  done
  section "frontend: format"
  npm run format:check
  section "frontend: typecheck"
  npm run typecheck
  section "frontend: lint"
  npm run lint
  section "frontend: knip"
  npm run knip
  section "frontend: tests"
  npm test
  section "frontend: build"
  # The typecheck gate above already passed: bundle only (`npm run build` would check twice).
  npm run build:bundles
  section "site: build with docs and link check"
  npm run site:build
fi

if want rust && need cargo; then
  section "rust: fmt"
  cargo fmt --all -- --check
  # The iOS app computes the protocol's cryptography with CryptoKit (#2211, docs/mobile.md,
  # "Native app"): `ring` must not come back into its build through a feature or a dependency.
  section "rust: no ring in the iOS protocol (CryptoKit, #2211)"
  ios_ring="$(cargo tree -q --locked -p gitoodo-mobile --target aarch64-apple-ios -e normal,build -i ring)"
  if grep -q "gitoodo-mobile-protocol v" <<<"$ios_ring"; then
    printf '%s\n' "$ios_ring" >&2
    echo "ring is in the iOS protocol build; the protocol takes CryptoKit there (crates/mobile-protocol, feature ring)" >&2
    exit 1
  fi
  section "rust: clippy"
  cargo clippy --workspace --all-targets --locked -- -D warnings
  # The test build for the real-app checks (docs/test-access.md) compiles its own fixture code;
  # without this it broke unnoticed when a model struct gained a field. Its own tests (the modules
  # that exist only with the feature) run here too: `cargo test --workspace` never builds them, so
  # a stale expectation there stayed red unnoticed (#1553).
  section "rust: test-access build and its own tests"
  cargo test -p gitoodo-app --features test-access --all-targets --locked -- test_access:: test_showcase
  section "rust: tests"
  cargo test --workspace --locked
  section "rust: unused dependencies (cargo-machete)"
  if need cargo-machete; then cargo machete; fi
  section "rust: advisories, licences, sources (cargo-deny)"
  if need cargo-deny; then cargo deny --locked check; fi
fi

# Only when chosen: the store builds take minutes and need the Android SDK/NDK (and Xcode for iOS).
# Unsigned on purpose; the signing variables are dropped so a runner's keys never sign a CI build.
# mobile = android + ios; a group named in GATES_SKIP stays out.
mobile_android=0 mobile_ios=0
if [ -n "$only" ]; then
  if want mobile || want android; then mobile_android=1; fi
  if want mobile || want ios; then mobile_ios=1; fi
  [[ ",$skip_groups," == *",android,"* ]] && mobile_android=0
  [[ ",$skip_groups," == *",ios,"* ]] && mobile_ios=0
fi
if [ "$mobile_ios" = 1 ] && [ "$(uname -s)" != Darwin ]; then
  if want ios; then echo "GATES_ONLY=ios: the iOS build needs macOS and Xcode" >&2; exit 1; fi
  echo "SKIPPED: the iOS build needs macOS and Xcode (run GATES_ONLY=ios on a Mac)"
  skipped+=("ios (not macOS)")
  mobile_ios=0
fi
if [ "$mobile_android$mobile_ios" != 00 ] && need node; then
  section "mobile: frontend dependencies"
  want node || npm ci --no-audit --no-fund --fetch-retries=5
  if [ "$mobile_android" = 1 ]; then
    section "mobile: Android AAB for the store (unsigned, arm64)"
    if [ -e src-mobile/gen/android/keystore.properties ]; then
      echo "unsigned gate needs a checkout without keystore.properties" >&2
      exit 1
    fi
    env -u GITOODO_ANDROID_KEYSTORE -u APPLE_DEVELOPMENT_TEAM node scripts/mobile.ts release android --target aarch64
  fi
  if [ "$mobile_ios" = 1 ]; then
    section "mobile: iOS IPA for the store (unsigned)"
    need xcodebuild
    env -u GITOODO_ANDROID_KEYSTORE -u APPLE_DEVELOPMENT_TEAM node scripts/mobile.ts release ios
  fi
fi

section ""
echo "step durations:"
printf '%s\n' "${timings[@]}"
what="all repo gates"
[ -z "$only" ] || what="the $only gates (GATES_ONLY=$only, the other gates did not run)"
if [ "${#skipped[@]}" -eq 0 ]; then
  echo "$what green in $((SECONDS - gates_start)) s"
else
  echo "$what green in $((SECONDS - gates_start)) s, but NOT complete."
  echo "SKIPPED (tool not installed): ${skipped[*]}"
  echo "Run \`GATES_FULL=1 bash scripts/ci-gates.sh\` locally for the full gates."
fi
