#!/usr/bin/env bash
# Test of uninstall.sh --keep-repos and --dry-run (#771): Gitoodo's worktrees and branches leave
# the working copies when nothing would be lost; everything else stays. Runs only the
# working-copy step (GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY) against a temp HOME with a temp bare
# origin and temp clones, so no real app, setting, token or repository is touched. macOS only
# (the uninstaller reads the settings with plutil).
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/uninstall.sh"
[ "$(uname -s)" = "Darwin" ] || { echo "skip: uninstall.sh is for macOS"; exit 0; }
command -v git >/dev/null 2>&1 || { echo "skip: git missing"; exit 0; }

tmp="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$tmp"' EXIT
home="$tmp/home"
config="$home/Library/Application Support/de.gitoodo.app"
mkdir -p "$config" "$home/Developer"
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t \
  GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t

fails=0
check() { # check <description> <command…>
  local what="$1"; shift
  if "$@"; then echo "ok    $what"; else echo "FAIL  $what"; fails=$((fails + 1)); fi
}
g() { git -C "$@" >/dev/null 2>&1; }
commit() { # commit <dir> <file>
  echo "$2" >"$1/$2"; g "$1" add "$2"; g "$1" commit -m "$2"
}
has_branch() { git -C "$1" show-ref --verify --quiet "refs/heads/$2"; }
no_branch() { ! has_branch "$@"; }
run() { HOME="$home" GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY=1 bash "$script" "$@" 2>&1; }

# Origin with one commit, three working copies of it.
git init -q --bare -b main "$tmp/origin.git"
git init -q -b main "$tmp/seed"
commit "$tmp/seed" base
g "$tmp/seed" remote add origin "$tmp/origin.git"
g "$tmp/seed" push origin main
clone="$home/gitoodo/repos/acme/app" # in the default clone root
projects="$home/Developer/app2"      # found in a projects folder
own="$tmp/own/app3"                  # a repository's own local path
for dir in "$clone" "$projects" "$own"; do git clone -q "$tmp/origin.git" "$dir"; done
cat >"$config/orchestration.json" <<EOF
{"dispatch": {"projects_folders": ["~/Developer"]},
 "repos": [{"account_id": "a", "full_name": "acme/app3", "local_path": "$own"}, {"account_id": "a", "full_name": "acme/x"}]}
EOF
root="$home/gitoodo/worktrees"

# Clone: clean and pushed (removed), dirty (kept), unpushed commit (kept).
g "$clone" worktree add -b gitoodo/1-clean "$root/app/1"
commit "$root/app/1" one
g "$root/app/1" push origin gitoodo/1-clean
g "$clone" worktree add -b gitoodo/2-dirty "$root/app/2"
echo wip >"$root/app/2/wip.txt"
g "$clone" worktree add -b gitoodo/3 "$root/app/3"
commit "$root/app/3" three
# Projects-folder copy: clean issue worktree (removed), a marked worktree elsewhere (removed), an
# agent session (stays), the user's own worktree on an issue-like branch (stays).
g "$projects" worktree add -b gitoodo/4-x "$root/app2/4"
g "$projects" worktree add -b gitoodo/5-m "$tmp/elsewhere/5"
echo '{"issue":"a/acme/app2#5","branch":"gitoodo/5-m","created_at":0}' \
  >"$projects/.git/worktrees/5/gitoodo-owner"
g "$projects" worktree add -b agent-session/1 "$root/app2/session-1"
g "$projects" worktree add -b gitoodo/6-user "$tmp/userwt"
# A worktree whose folder is already gone: its entry is pruned, its (saved) branch deleted.
g "$projects" worktree add -b gitoodo/11-gone "$root/app2/11"
rm -rf "$root/app2/11"
# Own path: branches only, plus the user's stash and changes.
g "$own" branch gitoodo/7-done
g "$own" checkout -q -b gitoodo/8-local
commit "$own" eight
g "$own" checkout -q main
g "$own" branch feature/x
g "$own" branch gitoodo-backup/9
g "$own" branch gitoodo/x-10
echo stash >"$own/base"; g "$own" stash push -m keep-me
echo change >"$own/base"
state() { # what must not change in a dry run
  local dir
  for dir in "$clone" "$projects" "$own"; do
    git -C "$dir" worktree list --porcelain; git -C "$dir" for-each-ref; git -C "$dir" stash list
  done
  find "$root" | sort
}
before="$(state)"

# An install the app has not moved from the former identifier yet (#595): its settings are read
# where they are, so the projects folder is still searched.
legacy="$home/Library/Application Support/online.lindstedt.gitoodo"
mv "$config" "$legacy"
legacy_dry="$(run --dry-run --keep-repos)"
mv "$legacy" "$config"
check "former identifier's settings are read" grep -q "worktree  $root/app2/4 (gitoodo/4-x)" <<<"$legacy_dry"
check "dry run with them changes nothing" [ "$before" = "$(state)" ]

dry="$(run --dry-run --keep-repos)"
printf '%s\n' "$dry"
check "dry run changes nothing" [ "$before" = "$(state)" ]
check "dry run names the clean worktree" grep -q "worktree  $root/app/1 (gitoodo/1-clean)" <<<"$dry"
check "dry run names its branch" grep -q "branch    gitoodo/1-clean in $clone" <<<"$dry"
check "dry run names the done branch" grep -q "branch    gitoodo/7-done in $own" <<<"$dry"
check "dry run keeps the dirty one" grep -q "$root/app/2 (gitoodo/2-dirty): uncommitted changes" <<<"$dry"
check "dry run keeps the unpushed one" grep -q "$root/app/3 (gitoodo/3): 1 commits not on origin" <<<"$dry"

out="$(run --keep-repos)"
printf '%s\n' "$out"
check "clean worktree removed" [ ! -e "$root/app/1" ]
check "its branch deleted" no_branch "$clone" gitoodo/1-clean
check "dirty worktree kept" [ -f "$root/app/2/wip.txt" ]
check "unpushed worktree kept" [ -d "$root/app/3" ]
check "unpushed branch kept" has_branch "$clone" gitoodo/3
check "clean issue worktree in the projects copy removed" [ ! -e "$root/app2/4" ]
check "marked worktree outside the root removed" [ ! -e "$tmp/elsewhere/5" ]
check "agent session kept" [ -d "$root/app2/session-1" ]
check "agent session branch kept" has_branch "$projects" agent-session/1
check "the user's own worktree kept" [ -d "$tmp/userwt" ]
check "its branch kept" has_branch "$projects" gitoodo/6-user
check "pushed issue branch deleted" no_branch "$own" gitoodo/7-done
check "unpushed issue branch kept" has_branch "$own" gitoodo/8-local
for b in feature/x gitoodo-backup/9 gitoodo/x-10; do check "user branch $b kept" has_branch "$own" "$b"; done
check "stash kept" grep -q keep-me <<<"$(git -C "$own" stash list)"
check "working-tree change kept" grep -q change "$own/base"
check "clones kept" [ -d "$clone/.git" ]
check "stale entry pruned" eval "! git -C \"\$projects\" worktree list | grep -q app2/11"
check "its branch deleted" no_branch "$projects" gitoodo/11-gone
check "dry run names the stale entry" grep -q "app2/11 (folder already gone)" <<<"$dry"
check "output lists what was kept" grep -q "1 commits not on origin" <<<"$out"

[ "$fails" = 0 ] || { echo "$fails check(s) failed"; exit 1; }
echo "uninstall --keep-repos: all checks passed"
