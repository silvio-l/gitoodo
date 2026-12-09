#!/usr/bin/env bash
# Before the Rust gates (#1410): is there room for the build? A fresh target folder takes about
# 10 GB; a run that starts with less fails somewhere in the middle with "No space left on device",
# or tests that read the disk see it nearly full. This stops at once with a clear message.
#   gate-disk-room.sh <target-dir>
# Needed: GATES_MIN_FREE_GB, else 10 GB without a target folder and 4 GB with one (its build
# output is reused). GATES_MIN_FREE_GB=0 switches the check off.
set -euo pipefail
target="${1:?usage: gate-disk-room.sh <target-dir>}"
if [ -n "${GATES_MIN_FREE_GB:-}" ]; then
  need_gb="$GATES_MIN_FREE_GB"
elif [ -d "$target" ]; then
  need_gb=4
else
  need_gb=10
fi
case "$need_gb" in '' | *[!0-9]*) echo "GATES_MIN_FREE_GB: not a whole number of GB: '$need_gb'" >&2; exit 2 ;; esac
[ "$need_gb" -gt 0 ] || exit 0
# The volume the target folder is (or will be) on: its nearest existing folder.
probe="$target"
while [ ! -d "$probe" ]; do
  parent="$(dirname "$probe")"
  [ "$parent" != "$probe" ] || break
  probe="$parent"
done
# POSIX output, 1024-byte blocks: the same columns on macOS, Linux and Git Bash.
free_kb="$(df -Pk "$probe" | awk 'NR == 2 { print $4 }')"
case "$free_kb" in
  '' | *[!0-9]*) echo "disk room: could not read the free space of $probe; checking skipped" >&2; exit 0 ;;
esac
need_kb=$((need_gb * 1024 * 1024))
if [ "$free_kb" -lt "$need_kb" ]; then
  free_gb="$(LC_ALL=C awk -v kb="$free_kb" 'BEGIN { printf "%.1f", kb / 1048576 }')"
  echo "not enough disk space for the Rust gates: ${free_gb} GB free on the volume of $target, ${need_gb} GB needed." >&2
  echo "Free up space (e.g. \`cargo clean\` in other checkouts) and run the gates again;" >&2
  echo "GATES_MIN_FREE_GB=<n> sets the requirement, 0 switches this check off." >&2
  exit 1
fi
