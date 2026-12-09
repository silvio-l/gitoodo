#!/usr/bin/env bash
# Test of gate-disk-room.sh (#1410) with a fake `df` that reports the free space the case sets:
# too little stops with a clear message, enough passes, an existing target folder needs less, and
# GATES_MIN_FREE_GB sets or switches off the requirement. Temp folder only.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/gate-disk-room.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/repo"
cat >"$tmp/bin/df" <<'DF'
#!/bin/sh
echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
echo "/dev/fake 500000000 1 ${FAKE_FREE_KB} 1% /"
DF
chmod +x "$tmp/bin/df"
fails=0
gb=$((1024 * 1024))
# run <free-kb> <target> [VAR=value ...]: status and stderr of the check.
run() {
  local free="$1" target="$2"
  shift 2
  set +e
  out="$(env PATH="$tmp/bin:$PATH" FAKE_FREE_KB="$free" "$@" bash "$script" "$target" 2>&1)"
  status=$?
  set -e
}
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1 (status $status: $out)"; fails=$((fails + 1)); fi; }

run $((1 * gb)) "$tmp/repo/target"
check "fresh target, 1 GB free: stops" "[ $status = 1 ]"
check "the message names free and needed space" "[[ \"\$out\" == *'1.0 GB free'*'10 GB needed'* ]]"
check "the message says how to go on" "[[ \"\$out\" == *GATES_MIN_FREE_GB* ]]"
run $((1 * gb)) "$tmp/repo/target" LC_ALL=de_DE.UTF-8
check "a German locale keeps the decimal point" "[[ \"\$out\" == *'1.0 GB free'* ]]"
run $((12 * gb)) "$tmp/repo/target"
check "fresh target, 12 GB free: passes" "[ $status = 0 ]"
mkdir -p "$tmp/repo/target"
run $((5 * gb)) "$tmp/repo/target"
check "existing target, 5 GB free: passes" "[ $status = 0 ]"
run $((3 * gb)) "$tmp/repo/target"
check "existing target, 3 GB free: stops" "[ $status = 1 ]"
run $((3 * gb)) "$tmp/repo/target" GATES_MIN_FREE_GB=2
check "GATES_MIN_FREE_GB lowers the requirement" "[ $status = 0 ]"
run 0 "$tmp/repo/target" GATES_MIN_FREE_GB=0
check "GATES_MIN_FREE_GB=0 switches it off" "[ $status = 0 ]"
run $((20 * gb)) "$tmp/repo/target" GATES_MIN_FREE_GB=lots
check "a wrong GATES_MIN_FREE_GB is refused" "[ $status = 2 ]"
run unknown "$tmp/repo/target"
check "an unreadable df skips the check" "[ $status = 0 ]"

[ "$fails" = 0 ] || { echo "$fails check(s) failed" >&2; exit 1; }
echo "gate-disk-room: all checks passed"
