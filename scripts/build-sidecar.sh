#!/usr/bin/env bash
# Builds the `gitoodo` CLI and places it where Tauri expects the sidecar
# (src-tauri/binaries/gitoodo-<target-triple>, #355). Run before a direct-distribution bundle:
#   bash scripts/build-sidecar.sh && npm run tauri build -- --config src-tauri/tauri.sidecar.conf.json
# The store builds ship no sidecar: they are sandboxed and install no services.
set -euo pipefail
cd "$(dirname "$0")/.."

triple="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
target_dir="${CARGO_TARGET_DIR:-target}"
mkdir -p src-tauri/binaries
cargo build --release -p gitoodo-cli --target "$triple"

ext=""
case "$triple" in *windows*) ext=".exe" ;; esac
# Cargo writes to CARGO_TARGET_DIR when set; copying from ./target would ship a stale binary.
cp "$target_dir/$triple/release/gitoodo$ext" "src-tauri/binaries/gitoodo-$triple$ext"
echo "sidecar: src-tauri/binaries/gitoodo-$triple$ext"
