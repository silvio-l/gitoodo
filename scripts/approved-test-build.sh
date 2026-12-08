#!/bin/sh
set -eu
export CARGO_TARGET_DIR="$PWD/target"
npm ci
cargo build --locked -p gitoodo-cli
APPLE_SIGNING_IDENTITY=- VITE_TEST_ACCESS=1 VITE_TEST_PERFORMANCE=1 npx --no-install tauri build --debug --bundles app \
  --features test-access --config src-tauri/tauri.test-access.conf.json
