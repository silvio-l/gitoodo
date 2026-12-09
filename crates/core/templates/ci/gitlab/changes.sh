# shellcheck shell=sh
set -eu

is_doc_path() {
  changed_rel="$1"
  case "$changed_rel" in
    tests/*|*/tests/*|test/*|*/test/*|__tests__/*|*/__tests__/*|fixtures/*|*/fixtures/*|testdata/*|*/testdata/*|snapshots/*|*/snapshots/*|templates/*|*/templates/*)
      return 1
      ;;
  esac
  base_name="${changed_rel##*/}"
  lower_base="$(printf '%s' "$base_name" | tr '[:upper:]' '[:lower:]')"
  case "$lower_base" in
    requirements*.txt|constraints*.txt|cmakelists.txt|runtime.txt)
      return 1
      ;;
  esac
  case "$changed_rel" in
    src/*|*/src/*)
      case "$lower_base" in
        readme|readme.md|readme.markdown|readme.rst|readme.adoc|readme.txt|\
        changelog|changelog.md|changelog.markdown|changelog.rst|changelog.adoc|changelog.txt|\
        contributing|contributing.md|contributing.rst|contributing.adoc|contributing.txt|\
        architecture.md|license|license-*|license.*|copying|copying.*|notice|notice.*|authors|authors.*)
          return 0
          ;;
        *)
          return 1
          ;;
      esac
      ;;
  esac
  case "$lower_base" in
    *.md|*.markdown|*.rst|*.adoc)
      return 0
      ;;
    .mailmap|readme|readme.txt|changelog|changelog.txt|changes|changes.txt|news|news.txt|\
    history|history.txt|contributing|contributing.txt|code_of_conduct|code_of_conduct.txt|\
    security|security.txt|license|license-*|license.txt|copying|copying.txt|\
    notice|notice.txt|authors|authors.txt|contributors|contributors.txt|patents|patents.txt)
      return 0
      ;;
  esac
  case "$changed_rel" in
    docs/*|*/docs/*|doc/*|*/doc/*)
      case "$lower_base" in
        *.txt|*.png|*.svg|*.jpg|*.jpeg|*.gif|*.webp|*.pdf|*.drawio|*.puml|*.mermaid)
          return 0
          ;;
      esac
      ;;
  esac
  return 1
}

ensure_commit() {
  commit_id="$1"
  [ -n "$commit_id" ] || return 1
  case "$commit_id" in
    0000000000000000000000000000000000000000*)
      return 1
      ;;
  esac
  if git cat-file -e "${commit_id}^{commit}" 2>/dev/null; then
    return 0
  fi
  if git remote get-url origin >/dev/null 2>&1; then
    git fetch -q --no-tags --depth=100 origin "$commit_id" 2>/dev/null || true
  fi
  git cat-file -e "${commit_id}^{commit}" 2>/dev/null
}

resolve_push_baseline() {
  head_sha="$1"
  if [ -f .ci-state/last-verified-sha ]; then
    cached_sha="$(tr -d ' \t\r\n' < .ci-state/last-verified-sha)"
    if [ -n "$cached_sha" ] && [ "$cached_sha" != "$head_sha" ] && ensure_commit "$cached_sha"; then
      if git merge-base --is-ancestor "$cached_sha" "$head_sha" 2>/dev/null; then
        printf '%s\n' "$cached_sha"
        return 0
      fi
    fi
  fi
  if [ -n "${CI_API_V4_URL:-}" ] && [ -n "${CI_PROJECT_ID:-}" ] && [ -n "${CI_COMMIT_BRANCH:-}" ] && command -v curl >/dev/null 2>&1; then
    api_url="${CI_API_V4_URL}/projects/${CI_PROJECT_ID}/pipelines?ref=${CI_COMMIT_BRANCH}&status=success&source=push&per_page=5"
    if [ -n "${CI_JOB_TOKEN:-}" ]; then
      api_json="$(curl -fsSL --max-time 5 --header "JOB-TOKEN: ${CI_JOB_TOKEN}" "$api_url" 2>/dev/null || true)"
    else
      api_json="$(curl -fsSL --max-time 5 "$api_url" 2>/dev/null || true)"
    fi
    if [ -n "$api_json" ]; then
      api_shas="$(printf '%s' "$api_json" | tr '{},' '\n\n\n' | sed -n 's/.*"sha"[[:space:]]*:[[:space:]]*"\([0-9a-fA-F]\{7,64\}\)".*/\1/p')"
      for candidate_sha in $api_shas; do
        if [ "$candidate_sha" != "$head_sha" ] && ensure_commit "$candidate_sha"; then
          if git merge-base --is-ancestor "$candidate_sha" "$head_sha" 2>/dev/null; then
            printf '%s\n' "$candidate_sha"
            return 0
          fi
        fi
      done
    fi
  fi
  return 1
}

pipeline_source="${CI_PIPELINE_SOURCE:-push}"
head_sha="${CI_COMMIT_SHA:-HEAD}"
if [ "$head_sha" = "HEAD" ]; then
  head_sha="$(git rev-parse HEAD)"
fi
target_branch="${GITOODO_TARGET_BRANCH:-${CI_DEFAULT_BRANCH:-}}"
stack_label="${GITOODO_STACK_LABEL:-Project}"
gate_label="${GITOODO_GATE_LABEL:-${stack_label} gate}"
full_label="${GITOODO_FULL_LABEL:-${stack_label} full}"

docs_only="false"
run_full="false"
verify_push_sha=""
base_sha=""

case "$pipeline_source" in
  web|api|schedule|trigger|chat)
    printf '==> Manual or scheduled run (%s): running gate and full suite.\n' "$pipeline_source"
    docs_only="false"
    run_full="true"
    ;;
  merge_request_event)
    run_full="false"
    if [ -n "${CI_MERGE_REQUEST_DIFF_BASE_SHA:-}" ] && ensure_commit "$CI_MERGE_REQUEST_DIFF_BASE_SHA"; then
      base_sha="$CI_MERGE_REQUEST_DIFF_BASE_SHA"
    elif [ -n "${CI_MERGE_REQUEST_TARGET_BRANCH_NAME:-}" ]; then
      mr_target="$CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
      if git rev-parse --verify -q "origin/${mr_target}^{commit}" >/dev/null 2>&1; then
        base_sha="$(git merge-base "origin/${mr_target}" "$head_sha" 2>/dev/null || true)"
      elif git rev-parse --verify -q "${mr_target}^{commit}" >/dev/null 2>&1; then
        base_sha="$(git merge-base "$mr_target" "$head_sha" 2>/dev/null || true)"
      elif git remote get-url origin >/dev/null 2>&1 && git fetch -q --no-tags --depth=100 origin "$mr_target" 2>/dev/null; then
        base_sha="$(git merge-base FETCH_HEAD "$head_sha" 2>/dev/null || true)"
      fi
    fi
    if [ -z "$base_sha" ]; then
      printf '==> Merge request diff base unavailable; running code gate.\n'
    fi
    ;;
  push)
    run_full="true"
    if [ -n "$target_branch" ] && [ "${CI_COMMIT_BRANCH:-}" = "$target_branch" ]; then
      verify_push_sha="$head_sha"
    fi
    base_sha="$(resolve_push_baseline "$head_sha" || true)"
    if [ -z "$base_sha" ]; then
      printf '==> No prior verified push baseline on %s; running gate and full suite.\n' "${CI_COMMIT_BRANCH:-$target_branch}"
    else
      printf '==> Comparing post-merge commit %s against last verified baseline %s.\n' "$head_sha" "$base_sha"
    fi
    ;;
  *)
    docs_only="false"
    run_full="false"
    ;;
esac

if [ -n "$base_sha" ]; then
  git -c core.quotePath=false diff --no-renames --name-only "$base_sha" "$head_sha" > .gitlab-ci.changed-files.txt
  total_files=0
  code_files=0
  while IFS= read -r changed_path; do
    changed_path="${changed_path%$(printf '\r')}"
    [ -n "$changed_path" ] || continue
    total_files=$((total_files + 1))
    if is_doc_path "$changed_path"; then
      printf '  [docs] %s\n' "$changed_path"
    else
      printf '  [code] %s\n' "$changed_path"
      code_files=$((code_files + 1))
    fi
  done < .gitlab-ci.changed-files.txt
  if [ "$total_files" -gt 0 ] && [ "$code_files" -eq 0 ]; then
    docs_only="true"
    printf '==> Pure documentation change (%s file(s)): skipping build and test containers.\n' "$total_files"
  else
    docs_only="false"
    printf '==> Code or configuration change (%s of %s file(s)): running %s checks.\n' "$code_files" "$total_files" "$stack_label"
  fi
fi

safe_source="$(printf '%s' "$pipeline_source" | tr -cd 'A-Za-z0-9_.-')"
safe_verify_sha="$(printf '%s' "$verify_push_sha" | tr -cd '0-9a-fA-F')"

if [ "$docs_only" = "true" ]; then
  cat > .gitlab-ci.plan.yml <<EOF
include:
  - local: .gitlab-ci.yml

variables:
  PARENT_PIPELINE_SOURCE: "${safe_source}"
  VERIFY_PUSH_SHA: "${safe_verify_sha}"

Docs only (build & full tests skipped):
  extends: .docs-only
  rules:
    - when: on_success

"${stack_label} gate - skipped (docs only)":
  extends: .stack-gate
  rules:
    - when: manual
      allow_failure: true

"${stack_label} full - skipped (docs only)":
  extends: .stack-full
  rules:
    - when: manual
      allow_failure: true
EOF
elif [ "$run_full" = "true" ]; then
  cat > .gitlab-ci.plan.yml <<EOF
include:
  - local: .gitlab-ci.yml

variables:
  PARENT_PIPELINE_SOURCE: "${safe_source}"
  VERIFY_PUSH_SHA: "${safe_verify_sha}"

"${gate_label}":
  extends: .stack-gate
  rules:
    - when: on_success

"${full_label}":
  extends: .stack-full
  needs:
    - job: "${gate_label}"
  rules:
    - when: on_success
EOF
else
  cat > .gitlab-ci.plan.yml <<EOF
include:
  - local: .gitlab-ci.yml

variables:
  PARENT_PIPELINE_SOURCE: "${safe_source}"
  VERIFY_PUSH_SHA: ""

"${gate_label}":
  extends: .stack-gate
  rules:
    - when: on_success

"${full_label} (on request)":
  extends: .stack-full
  needs:
    - job: "${gate_label}"
  rules:
    - when: manual
      allow_failure: true
EOF
fi
