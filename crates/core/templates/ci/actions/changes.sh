# shellcheck shell=sh
# Classify changed paths, bundle consecutive merges since the last green push run,
# and write clear status outputs and step summaries so skipped checks never hide silently.
set -eu

is_doc_path() {
  case "$1" in
    .github/ISSUE_TEMPLATE/* | .github/PULL_REQUEST_TEMPLATE/* | .github/FUNDING.yml)
      return 0 ;;
    .github/*/* | .forgejo/workflows/* | .gitea/workflows/*)
      return 1 ;;
    .github/*.md)
      return 0 ;;
    *.md | *.markdown | *.rst | *.adoc \
    | LICENSE | LICENSE.* | LICENSE-* | COPYING | COPYING.* | NOTICE | NOTICE.*)
      return 0 ;;
    *)
      return 1 ;;
  esac
}

event="${EVENT_NAME:-push}"
head_sha="${HEAD_SHA:-$(git rev-parse HEAD)}"
target_branch="${TARGET_BRANCH:-${GITHUB_REF_NAME:-}}"
out_file="${GITHUB_OUTPUT:-/dev/null}"
zero_sha="0000000000000000000000000000000000000000"

scope="code"
docs_only="false"
run_code="true"
run_full="false"
short_base="none"
summary=""

if [ "$event" = "workflow_dispatch" ]; then
  scope="manual"
  docs_only="false"
  run_code="true"
  if [ "${INPUT_FULL:-true}" = "false" ]; then
    run_full="false"
    summary="manual run requested (fast gate only; full suite skipped by input)"
  else
    run_full="true"
    summary="manual run requested (running fast gate and full suite)"
  fi
else
  base_candidate=""
  if [ "$event" = "pull_request" ]; then
    base_candidate="${PR_BASE_SHA:-}"
  elif [ "$event" = "push" ]; then
    base_candidate="${LAST_GREEN_SHA:-}"
    if [ -z "$base_candidate" ] && [ -n "$target_branch" ] \
      && [ -n "${API_URL:-}" ] && [ -n "${REPO:-}" ] && [ -n "${GH_TOKEN:-}" ] \
      && command -v python3 >/dev/null 2>&1; then
      base_candidate="$(last_green_push || true)"
    fi
  fi

  diff_base=""
  if [ -n "$base_candidate" ] && [ "$base_candidate" != "$zero_sha" ]; then
    if ! git cat-file -e "${base_candidate}^{commit}" 2>/dev/null; then
      git fetch -q --depth=200 origin "$base_candidate" 2>/dev/null || true
    fi
    if [ -f .git/shallow ] && { ! git cat-file -e "${base_candidate}^{commit}" 2>/dev/null \
      || ! git merge-base "$base_candidate" "$head_sha" >/dev/null 2>&1; }; then
      git fetch -q --unshallow origin 2>/dev/null || true
      git fetch -q origin "$base_candidate" 2>/dev/null || true
    fi
    if [ "$event" = "push" ]; then
      if [ "$base_candidate" != "$head_sha" ] \
        && git cat-file -e "${base_candidate}^{commit}" 2>/dev/null \
        && git merge-base --is-ancestor "$base_candidate" "$head_sha" 2>/dev/null; then
        diff_base="$base_candidate"
      fi
    elif git cat-file -e "${base_candidate}^{commit}" 2>/dev/null; then
      diff_base="$(git merge-base "$base_candidate" "$head_sha" 2>/dev/null || true)"
    fi
  fi

  if [ -n "$diff_base" ]; then
    short_base="$(git rev-parse --short=7 "$diff_base")"
    changed="$(git -c core.quotepath=false diff --no-renames --name-only "$diff_base" "$head_sha")"
    total=0
    non_doc=0
    if [ -n "$changed" ]; then
      while IFS= read -r path; do
        [ -n "$path" ] || continue
        total=$((total + 1))
        if ! is_doc_path "$path"; then
          non_doc=$((non_doc + 1))
        fi
      done <<EOF_PATHS
$changed
EOF_PATHS
    fi
    if [ "$total" -gt 0 ] && [ "$non_doc" -eq 0 ]; then
      docs_only="true"
      scope="docs-only"
      run_code="false"
      run_full="false"
      summary="docs-only change since $short_base ($total file(s)); build and full tests skipped"
    elif [ "$event" = "push" ]; then
      run_full="true"
      summary="code changed since last green commit $short_base ($total file(s)); running gate and full suite"
    else
      run_full="false"
      summary="code changed against $short_base ($total file(s)); running fast pre-merge gate (full suite post-merge)"
    fi
  else
    if [ "$event" = "push" ]; then
      run_full="true"
      summary="no prior green baseline on $target_branch; running gate and full suite"
    else
      run_full="false"
      summary="diff base unavailable; running fast pre-merge gate"
    fi
  fi
fi

{
  printf 'scope=%s\n' "$scope"
  printf 'docs_only=%s\n' "$docs_only"
  printf 'run_code=%s\n' "$run_code"
  printf 'run_full=%s\n' "$run_full"
  printf 'base_sha=%s\n' "$short_base"
  printf 'summary=%s\n' "$summary"
} >> "$out_file"

printf 'CI scope: %s (%s)\n' "$scope" "$summary"
if [ "${GITHUB_ACTIONS:-}" = "true" ]; then
  if [ "$docs_only" = "true" ]; then
    printf '::notice title=Skipped build and full tests::%s\n' "$summary"
  elif [ "$run_full" = "false" ]; then
    printf '::notice title=Skipped expensive suite before merge::%s\n' "$summary"
  fi
fi

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  gate_state="running"
  full_state="running"
  if [ "$run_code" != "true" ]; then
    gate_state="skipped (docs-only change)"
  fi
  if [ "$run_full" != "true" ]; then
    if [ "$docs_only" = "true" ]; then
      full_state="skipped (docs-only change)"
    elif [ "$event" = "pull_request" ]; then
      full_state="skipped (runs after merge or via workflow_dispatch)"
    else
      full_state="skipped (disabled by workflow_dispatch input)"
    fi
  fi
  {
    printf '### CI Scope\n\n'
    printf '| Check | Status |\n| --- | --- |\n'
    printf '| Event | `%s` |\n' "$event"
    printf '| Scope | `%s` — %s |\n' "$scope" "$summary"
    printf '| Fast pre-merge gate | %s |\n' "$gate_state"
    printf '| Full build & integration suite | %s |\n' "$full_state"
  } >> "$GITHUB_STEP_SUMMARY"
fi
