# shellcheck shell=sh
set -eu

printf '==> Docs-only check: build and full test jobs were skipped.\n'

is_doc_file() {
  rel_path="$1"
  case "$rel_path" in
    tests/*|*/tests/*|test/*|*/test/*|__tests__/*|*/__tests__/*|fixtures/*|*/fixtures/*|testdata/*|*/testdata/*|snapshots/*|*/snapshots/*|templates/*|*/templates/*)
      return 1
      ;;
  esac
  file_base="${rel_path##*/}"
  lower_name="$(printf '%s' "$file_base" | tr '[:upper:]' '[:lower:]')"
  case "$lower_name" in
    requirements*.txt|constraints*.txt|cmakelists.txt|runtime.txt)
      return 1
      ;;
    *.png|*.svg|*.jpg|*.jpeg|*.gif|*.webp|*.pdf)
      return 1
      ;;
    *.md|*.markdown|*.rst|*.adoc|*.txt|.mailmap|\
    readme|changelog|changes|news|history|contributing|code_of_conduct|security|\
    license|license-*|copying|notice|authors|contributors|patents)
      return 0
      ;;
  esac
  return 1
}

git -c core.quotePath=false ls-files > .gitlab-ci.tracked-files.txt
checked_docs=0
conflict_errors=0

while IFS= read -r doc_path; do
  doc_path="${doc_path%$(printf '\r')}"
  [ -n "$doc_path" ] || continue
  [ -f "$doc_path" ] || continue
  if ! is_doc_file "$doc_path"; then
    continue
  fi
  checked_docs=$((checked_docs + 1))
  if awk '
    /^<<<<<<< / { state = 1; next }
    state == 1 && /^=======\r?$/ { state = 2; next }
    state == 2 && /^>>>>>>> / { found = 1; exit 0 }
    END { exit(found ? 0 : 1) }
  ' "$doc_path"; then
    printf 'ERROR: unresolved Git merge conflict markers in %s\n' "$doc_path" >&2
    conflict_errors=1
  fi
done < .gitlab-ci.tracked-files.txt

rm -f .gitlab-ci.tracked-files.txt

if [ "$conflict_errors" -ne 0 ]; then
  exit 1
fi

printf 'Checked %s documentation file(s); no conflict markers found.\n' "$checked_docs"

if [ -n "${VERIFY_PUSH_SHA:-}" ]; then
  mkdir -p .ci-state
  printf '%s\n' "$VERIFY_PUSH_SHA" > .ci-state/last-verified-sha
  printf 'Recorded verified post-merge baseline %s (docs-only).\n' "$VERIFY_PUSH_SHA"
fi
