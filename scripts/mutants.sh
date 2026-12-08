#!/usr/bin/env bash
# Run cargo-mutants against the critical Rust modules configured in .cargo/mutants.toml (#2348).
#
# Usage:
#   bash scripts/mutants.sh                        # all configured critical modules
#   bash scripts/mutants.sh --in-diff              # only code touched by git diff HEAD
#   bash scripts/mutants.sh --in-diff path.diff    # only code touched by a specific diff file
#   bash scripts/mutants.sh --jobs 4               # parallel build/test jobs
#   bash scripts/mutants.sh --output dir           # custom output directory (default: target/mutants)
#   bash scripts/mutants.sh --re logging/redact    # further restrict the configured selection
#
# Environment:
#   MUTANTS_REQUIRED=1   fail instead of skipping when cargo-mutants is not installed (used in CI)
#   MUTANTS_TIMEOUT=<s>  per-mutant timeout in seconds (optional)
#
# Docs: CONTRIBUTING.md
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"

if ! command -v cargo-mutants >/dev/null 2>&1; then
  if [ "${MUTANTS_REQUIRED:-0}" = "1" ]; then
    echo "ERROR: cargo-mutants is not installed (MUTANTS_REQUIRED=1)." >&2
    echo "Install with: cargo install --locked cargo-mutants" >&2
    exit 1
  fi
  echo "SKIPPED: cargo-mutants is not installed."
  echo "Install for local mutation tests: cargo install --locked cargo-mutants"
  exit 0
fi

output_dir="target/mutants"
in_diff=""
in_diff_auto=0
extra_args=()

while [ "$#" -gt 0 ]; do
  case "$1" in
    -h|--help)
      sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    --output|-o)
      if [ "$#" -lt 2 ]; then
        echo "ERROR: $1 requires a directory path" >&2
        exit 64
      fi
      output_dir="$2"
      shift 2
      ;;
    --in-diff|-D)
      if [ "$#" -ge 2 ] && [ "${2#-}" = "$2" ]; then
        in_diff="$2"
        shift 2
      else
        in_diff_auto=1
        shift
      fi
      ;;
    *)
      extra_args+=("$1")
      shift
      ;;
  esac
done

if [ "$in_diff_auto" = 1 ]; then
  tmp_diff="$(mktemp "${TMPDIR:-/tmp}/gitoodo-mutants-diff.XXXXXX")"
  trap 'rm -f "$tmp_diff"' EXIT
  git diff HEAD -- crates/core/src >"$tmp_diff"
  if [ ! -s "$tmp_diff" ]; then
    echo "SKIPPED: no diff in crates/core/src against HEAD."
    exit 0
  fi
  in_diff="$tmp_diff"
fi

mkdir -p "$output_dir"
# Each worker links its own copy of the test binaries. Assertions need no debug symbols.
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"

cmd=(cargo mutants --package gitoodo-core --output "$output_dir")
if [ -n "$in_diff" ]; then
  cmd+=(--in-diff "$in_diff")
fi
if [ -n "${MUTANTS_TIMEOUT:-}" ]; then
  cmd+=(--timeout "$MUTANTS_TIMEOUT")
fi
if [ "${#extra_args[@]}" -gt 0 ]; then
  cmd+=("${extra_args[@]}")
fi

set +e
"${cmd[@]}"
status=$?
set -e

out_dir="$output_dir/mutants.out"
count_lines() {
  if [ -f "$1" ]; then
    awk 'NF { c++ } END { print c + 0 }' "$1"
  else
    echo 0
  fi
}

caught="$(count_lines "$out_dir/caught.txt")"
missed="$(count_lines "$out_dir/missed.txt")"
timeout="$(count_lines "$out_dir/timeout.txt")"
unviable="$(count_lines "$out_dir/unviable.txt")"

echo
echo "=== Mutation test summary (#2348) ==="
echo "caught: $caught, missed: $missed, timeout: $timeout, unviable: $unviable"

if [ "$missed" -gt 0 ] || [ "$timeout" -gt 0 ]; then
  echo
  echo "Surviving mutants (add a test or a commented exclude_re entry in .cargo/mutants.toml):"
  if [ -s "$out_dir/missed.txt" ]; then
    sed 's/^/  [missed]  /' "$out_dir/missed.txt"
  fi
  if [ -s "$out_dir/timeout.txt" ]; then
    sed 's/^/  [timeout] /' "$out_dir/timeout.txt"
  fi
  if [ "$status" -eq 0 ]; then
    status=2
  fi
  exit "$status"
fi

if [ "$status" -ne 0 ]; then
  echo "Mutation run failed with exit status $status (logs in $out_dir)." >&2
  exit "$status"
fi

if [ "$caught" -eq 0 ]; then
  if [ "$unviable" -eq 0 ] && [ -n "$in_diff" ]; then
    echo "No mutants matched the diff."
    exit 0
  fi
  echo "No viable mutants were tested." >&2
  exit 1
fi

echo "All viable mutants were caught."
exit 0
