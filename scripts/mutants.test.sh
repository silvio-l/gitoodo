#!/usr/bin/env bash
# Test of scripts/mutants.sh (#2348) with fake tools in a temp PATH:
# - missing cargo-mutants skips with exit 0 and a clear hint
# - missing cargo-mutants with MUTANTS_REQUIRED=1 fails with exit 1
# - surviving mutants are printed in the summary report and propagate non-zero exit status
# - all caught mutants report clean pass with exit 0
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/mutants.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin-empty" "$tmp/bin-fake" "$tmp/out"

# Minimal PATH containing standard utilities + git, but no cargo-mutants.
for tool in bash sh git sed awk mkdir rm mktemp basename dirname; do
  path="$(command -v "$tool" || true)"
  [ -n "$path" ] && ln -sf "$path" "$tmp/bin-empty/$tool"
done
cp -R "$tmp/bin-empty/." "$tmp/bin-fake/"

cat >"$tmp/bin-fake/cargo-mutants" <<'SH'
#!/bin/sh
exit 0
SH
chmod +x "$tmp/bin-fake/cargo-mutants"

cat >"$tmp/bin-fake/cargo" <<'SH'
#!/bin/sh
out=""
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--output" ]; then
    out="$2"
    shift 2
    continue
  fi
  shift
done
mkdir -p "$out/mutants.out"
printf '%s\n' "crates/core/src/logging/redact.rs:116:5: replace is_token_count_key -> bool with true" >"$out/mutants.out/caught.txt"
: >"$out/mutants.out/timeout.txt"
: >"$out/mutants.out/unviable.txt"
if [ "${FAKE_MISSED:-0}" = 1 ]; then
  printf '%s\n' "crates/core/src/question.rs:42:9: replace parse -> bool with false" >"$out/mutants.out/missed.txt"
  exit 2
fi
if [ "${FAKE_EMPTY:-0}" = 1 ]; then
  : >"$out/mutants.out/caught.txt"
fi
if [ "${FAKE_UNVIABLE:-0}" = 1 ]; then
  : >"$out/mutants.out/caught.txt"
  echo "unbuildable mutation" >"$out/mutants.out/unviable.txt"
fi
: >"$out/mutants.out/missed.txt"
exit 0
SH
chmod +x "$tmp/bin-fake/cargo"

run_wrapper() {
  local tool_path=$1
  shift
  status=0
  out="$(env -i PATH="$tool_path" HOME="$tmp/no-home" "$@" 2>&1)" || status=$?
}
expect_status() {
  if [ "$status" -ne "$1" ]; then
    echo "Expected status $1, got $status: $out" >&2
    exit 1
  fi
}
expect_output() {
  if [[ "$out" != *"$1"* ]]; then
    echo "Missing '$1' in output: $out" >&2
    exit 1
  fi
}

run_wrapper "$tmp/bin-empty" bash "$script"
expect_status 0
expect_output 'SKIPPED: cargo-mutants'
expect_output 'cargo install'

run_wrapper "$tmp/bin-empty" MUTANTS_REQUIRED=1 bash "$script"
expect_status 1

run_wrapper "$tmp/bin-fake" bash "$script" --output "$tmp/out/clean"
expect_status 0
expect_output 'caught: 1, missed: 0'
expect_output 'All viable mutants were caught.'

run_wrapper "$tmp/bin-fake" FAKE_MISSED=1 bash "$script" --output "$tmp/out/missed"
expect_status 2
expect_output 'Surviving mutants'
expect_output 'crates/core/src/question.rs:42:9'

run_wrapper "$tmp/bin-fake" FAKE_EMPTY=1 bash "$script" --output "$tmp/out/empty" --in-diff sample.diff
expect_status 0
expect_output 'No mutants matched'

run_wrapper "$tmp/bin-fake" FAKE_UNVIABLE=1 bash "$script" --output "$tmp/out/unviable"
expect_status 1
echo "mutants.sh: all checks passed"
