#!/usr/bin/env bash
# The iOS app's cryptography (CryptoKit, #2211) in the iOS simulator against Rust's on this Mac:
# starts the desktop's end (`crates/mobile-protocol/examples/crypto_peer.rs`, ring) on a free port
# of this computer and runs `src-mobile/ios/Tests/GitoodoCryptoTests` in a simulator, which checks
# the shared vectors (`crates/mobile-protocol/vectors/crypto.json`) and pairs, calls and receives
# pushes from that peer. Fails when a test fails or the cross-tests did not run.
#
# Needs macOS with Xcode and an iOS simulator runtime (docs/mobile.md, "Checking changes").
# IOS_SIMULATOR=<name or UDID> picks the simulator; without it the first available iPhone.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
root="$PWD"

command -v xcodebuild >/dev/null 2>&1 || { echo "xcodebuild missing: the test needs Xcode" >&2; exit 1; }

# The plugin package depends on the Tauri Swift API next to it (`src-mobile/build.rs` copies it on
# an iOS build): the same copy from the tauri crate cargo resolved.
api="src-mobile/.tauri/tauri-api"
if [ ! -f "$api/Package.swift" ]; then
  tauri_manifest="$(cargo metadata --format-version 1 --locked |
    python3 -I -c 'import json,sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "tauri"))')"
  mkdir -p "$api"
  cp -R "$(dirname "$tauri_manifest")/mobile/ios-api/." "$api/"
fi

simulator="${IOS_SIMULATOR:-}"
if [ -z "$simulator" ]; then
  simulator="$(xcrun simctl list devices available -j |
    python3 -I -c 'import json,sys
for runtime, devices in json.load(sys.stdin)["devices"].items():
    if "iOS" in runtime:
        for d in devices:
            if "iPhone" in d["deviceTypeIdentifier"]:
                print(d["udid"]); raise SystemExit
')"
fi
[ -n "$simulator" ] || { echo "no available iPhone simulator (xcrun simctl list devices)" >&2; exit 1; }
case "$simulator" in
  *-*-*-*-*) destination="platform=iOS Simulator,id=$simulator" ;;
  *) destination="platform=iOS Simulator,name=$simulator" ;;
esac

scratch="$(mktemp -d)"
peer_pid=""
cleanup() {
  [ -z "$peer_pid" ] || kill "$peer_pid" 2>/dev/null || true
  rm -rf "$scratch"
}
trap cleanup EXIT

cargo build --locked -p gitoodo-mobile-protocol --example crypto_peer
"${CARGO_TARGET_DIR:-target}/debug/examples/crypto_peer" 0 >"$scratch/peer.log" 2>&1 &
peer_pid=$!
for _ in $(seq 50); do
  grep -q '^listening ' "$scratch/peer.log" && break
  sleep 0.1
done
peer="$(sed -n 's/^listening //p' "$scratch/peer.log")"
[ -n "$peer" ] || { cat "$scratch/peer.log" >&2; echo "the Rust peer did not start" >&2; exit 1; }
echo "Rust peer: $peer, simulator: $destination"

# The simulator reaches this Mac's loopback and its files; `TEST_RUNNER_` hands the variables to
# the test process.
cd src-mobile/ios
scheme=gitoodo-mobile-ios
set +e
TEST_RUNNER_GITOODO_CRYPTO_PEER="$peer" \
  TEST_RUNNER_GITOODO_CRYPTO_VECTORS="$root/crates/mobile-protocol/vectors/crypto.json" \
  xcodebuild test -parallel-testing-enabled NO CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= -scheme "$scheme" -destination "$destination" \
  -derivedDataPath "$scratch/derived" -only-testing:GitoodoCryptoTests 2>&1 | tee "$scratch/test.log"
status=${PIPESTATUS[0]}
set -e
[ "$status" -eq 0 ] || { echo "the CryptoKit tests failed" >&2; exit "$status"; }
if grep -q 'GITOODO_CRYPTO_PEER names no Rust peer' "$scratch/test.log" ||
  ! grep -q 'pairsCallsAndOpensPushes' "$scratch/test.log"; then
  echo "the cross-tests against the Rust peer did not run" >&2
  exit 1
fi
echo "CryptoKit (simulator) and Rust (this Mac) agree: vectors and cross-tests passed"
