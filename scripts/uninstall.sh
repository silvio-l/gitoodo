#!/usr/bin/env bash
# Removes Gitoodo from macOS without leftovers (#562):
#   curl -fsSL https://gitoodo.com/uninstall.sh | bash
# Stops and removes the services, the app, the `gitoodo` command, settings, caches, logs, web
# data, stored tokens, the agent skills and the privacy permissions. The coding assistants and
# Agent Desktop that Gitoodo installed in ~/.local/share/gitoodo/assistants (launchers in
# ~/.local/bin) stay: they work without Gitoodo; the script names the folder to remove by hand.
# The worktrees of its workers and their local `<prefix>/<n>-…` branches are removed from every
# working copy (your own checkouts too, #771), but only when nothing would be lost: no
# uncommitted changes and no commits that are not on origin. Other branches, stashes and your own
# changes are never touched. The repositories Gitoodo cloned are removed only after asking (or with
# --purge-repos), and never when they hold uncommitted or unpushed work. Your own checkouts
# (a repository's "local path") are never removed. Ends with a check that lists anything left.
#
# Options:
#   --dry-run       only show what would be removed and what would be kept, change nothing
#   --check         only list what is still there (exit 1 if anything is)
#   --purge-repos   also remove Gitoodo's clones and worktrees (when they are clean);
#                   --remove-repos is the same (as -RemoveRepos on Windows)
#   --keep-repos    keep the working copies without asking; only Gitoodo's worktrees and
#                   branches are removed from them
#   --yes           do not ask; repositories are kept unless --purge-repos is given
# Piped into `sh` instead of `bash`: macOS's sh is bash in POSIX mode, which lacks what this
# script uses; switch that off, and stop with the right command under any other shell.
if [ -z "${BASH_VERSION:-}" ]; then
  echo "gitoodo: run this with bash: curl -fsSL https://gitoodo.com/uninstall.sh | bash" >&2
  exit 1
fi
set +o posix
set -euo pipefail

identifier="de.gitoodo.app" # crates/core/src/paths.rs (scripts/check-identifier.py checks it)
# Gitoodo 0.1.x used another identifier (#595); the app moves its folders, services and tokens on
# its first start, and this script removes whatever of it is still there. The only other place
# besides crates/core/src/identity_migration.rs that may name it (scripts/check-identifier.py).
legacy_identifier="online.lindstedt.gitoodo"
identifiers=("$identifier" "$legacy_identifier")
labels=()
for id in "${identifiers[@]}"; do labels+=("$id.daemon" "$id.dispatcher"); done
labels+=("Gitoodo")
keychain_services=("gitoodo" "gitoodo.mirrored")
lib="$HOME/Library"
present() { [ -e "$1" ] || [ -L "$1" ]; }
config="$lib/Application Support/$identifier"
# Settings of an install whose app has not moved them yet are read where they are.
if [ ! -d "$config" ] && [ -d "$lib/Application Support/$legacy_identifier" ]; then
  config="$lib/Application Support/$legacy_identifier"
fi

mode="remove"
repos="ask"
assume_yes=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) mode="dry" ;;
    --check) mode="check" ;;
    --purge-repos | --remove-repos) repos="purge" ;;
    --keep-repos) repos="keep" ;;
    --yes | -y) assume_yes=1 ;;
    -h | --help) printf 'usage: uninstall.sh [--dry-run|--check] [--purge-repos|--keep-repos] [--yes]\n'; exit 0 ;;
    *) printf 'gitoodo: unknown option %s\n' "$arg" >&2; exit 2 ;;
  esac
done

say() { printf 'gitoodo: %s\n' "$*"; }
[ "$(uname -s)" = "Darwin" ] || { say "this uninstaller is for macOS"; exit 1; }
[ "$(id -u)" != "0" ] || { say "run the uninstaller as your own user, not with sudo"; exit 1; }

# --- What Gitoodo may have left ------------------------------------------------------------

# shellcheck disable=SC2088 # "~" is matched literally, as written in orchestration.json
expand() { case "$1" in "~") printf '%s' "$HOME" ;; "~/"*) printf '%s/%s' "$HOME" "${1#\~/}" ;; *) printf '%s' "$1" ;; esac; }
setting() { # dispatch.<key> from orchestration.json, or the default
  local value=""
  [ -f "$config/orchestration.json" ] \
    && value="$(plutil -extract "dispatch.$1" raw -o - "$config/orchestration.json" 2>/dev/null || true)"
  expand "${value:-$2}"
}
# shellcheck disable=SC2088
clone_root="$(setting clone_root "~/gitoodo/repos")"
# shellcheck disable=SC2088
worktree_root="$(setting worktree_root "~/gitoodo/worktrees")"
branch_prefix="$(setting branch_prefix gitoodo)"
setting_list() { # the strings of an array in orchestration.json ($1 like dispatch.projects_folders)
  local i=0 value
  [ -f "$config/orchestration.json" ] || return 0
  while value="$(plutil -extract "$1.$i" raw -o - "$config/orchestration.json" 2>/dev/null)"; do
    expand "$value"; printf '\n'; i=$((i + 1))
  done
}
repo_paths() { # the "local path" of every repository that has one
  local i=0 value
  [ -f "$config/orchestration.json" ] || return 0
  while plutil -extract "repos.$i" json -o /dev/null "$config/orchestration.json" 2>/dev/null; do
    value="$(plutil -extract "repos.$i.local_path" raw -o - "$config/orchestration.json" 2>/dev/null || true)"
    [ -z "$value" ] || { expand "$value"; printf '\n'; }
    i=$((i + 1))
  done
}

apps=()
for candidate in "/Applications/Gitoodo.app" "$HOME/Applications/Gitoodo.app"; do
  [ -d "$candidate" ] && apps+=("$candidate")
done
link=""
if [ -f "$config/install.json" ]; then
  recorded_app="$(plutil -extract app raw -o - "$config/install.json" 2>/dev/null || true)"
  link="$(plutil -extract link raw -o - "$config/install.json" 2>/dev/null || true)"
  if [ -n "$recorded_app" ] && [ -d "$recorded_app" ]; then
    case " ${apps[*]-} " in *" $recorded_app "*) ;; *) apps+=("$recorded_app") ;; esac
  fi
fi
links=()
for candidate in "$link" "$HOME/.local/bin/gitoodo" "/opt/homebrew/bin/gitoodo" "/usr/local/bin/gitoodo"; do
  [ -n "$candidate" ] || continue
  # Only links into a Gitoodo bundle or the stable CLI copy; never someone else's gitoodo.
  if [ -L "$candidate" ]; then
    case "$(readlink "$candidate")" in
      */Gitoodo.app/* | *"/$identifier/bin/gitoodo" | *"/$legacy_identifier/bin/gitoodo") links+=("$candidate") ;;
    esac
  fi
done

files=(
  "$lib/Caches/gitoodo-app"
  "$lib/WebKit/gitoodo"
  "$lib/WebKit/gitoodo-app"
)
for id in "${identifiers[@]}"; do
  files+=(
    "$lib/Application Support/$id"
    "$lib/Caches/$id"
    "$lib/Logs/$id"
    "$lib/WebKit/$id"
    "$lib/HTTPStorages/$id"
    "$lib/HTTPStorages/$id.binarycookies"
    "$lib/Saved Application State/$id.savedState"
    "$lib/Preferences/$id.plist"
    "$lib/Application Scripts/$id"
    "$lib/Containers/$id"
  )
done
# Gitoodo's scratch root and the names older versions used in the system temp folder (#771).
temp="${TMPDIR:-/tmp}"
temp="${temp%/}"
for candidate in "$temp/gitoodo" "$temp/gitoodo-sessions" "$temp"/gitoodo-deliver-*; do
  [ -e "$candidate" ] && files+=("$candidate")
done
# The agent skills the app installed in every assistant's folder (src-tauri/src/skill_catalog.rs,
# crates/core/src/desktop_rollout.rs): its own skill, every package carrying Gitoodo's manifest
# (Agent Desktop's skills, the retired lan-computer-use), a link an earlier app made from its own
# skill to the shared copy, and the app's backups. A folder of the same name without the manifest is the user's own.
skills() {
  local shared="$HOME/.agents/skills" codex="$HOME/.codex" dir name path
  case "${CODEX_HOME:-}" in /*) codex="$CODEX_HOME" ;; esac
  for dir in "$HOME/.claude/skills" "$shared" "$HOME/.gemini/skills" "$codex/skills"; do
    [ -d "$dir" ] || continue
    for path in "$dir"/*; do
      present "$path" || continue
      name="${path##*/}"
      if [ -L "$path" ]; then
        # Only the links the app made; links to the shared copy of other skills are the user's.
        case "$name" in gitoodo-questions | lan-computer-use) ;; *) continue ;; esac
        [ "$(readlink "$path")" = "$shared/$name" ] && printf '%s\n' "$path"
      elif [ -d "$path" ] && { [ "$name" = gitoodo-questions ] || [ -f "$path/.gitoodo-package.json" ]; }; then
        printf '%s\n' "$path"
      fi
    done
    [ -e "$dir/.gitoodo-backups" ] && printf '%s\n' "$dir/.gitoodo-backups"
  done
  return 0
}
while IFS= read -r path; do [ -n "$path" ] && files+=("$path"); done < <(skills)
for label in "${labels[@]}"; do files+=("$lib/LaunchAgents/$label.plist"); done
# The desktop helper of the former computer-use skill (replaced by Agent Desktop, #995): its app
# "Gitoodo Computer Use" with its login item in Application Support, its client state and targets.
lcu_label="lan-computer-use.agent"
lcu_bundle="de.gitoodo.app.lcu-agent"
labels+=("$lcu_label")
files+=(
  "$lib/Application Support/lan-computer-use"
  "$lib/LaunchAgents/$lcu_label.plist"
  "$HOME/.config/lan-computer-use"
  "$HOME/.cache/lan-computer-use"
)
keychain_left() { # services that still hold entries
  local service
  for service in "${keychain_services[@]}"; do
    security find-generic-password -s "$service" >/dev/null 2>&1 && printf '%s\n' "$service"
  done
  return 0
}
keychain_remove() { # one entry per call; bounded so a refused delete cannot loop
  local service
  for service in "${keychain_services[@]}"; do
    for _ in $(seq 200); do
      security find-generic-password -s "$service" >/dev/null 2>&1 || break
      security delete-generic-password -s "$service" >/dev/null 2>&1 || break
    done
  done
}
loaded() { launchctl print "gui/$(id -u)/$1" >/dev/null 2>&1; }
# The app, its CLI and service helper (Contents/MacOS, Contents/Helpers), the installed copies
# in bin/ (plain CLI and GitoodoService.app, #594) and the services launchd runs as login items of
# the app, whose command line is just `gitoodo classifier` / `gitoodo dispatcher` (BundleProgram).
running="Gitoodo.app/Contents/(MacOS|Helpers)/|($identifier|$legacy_identifier)/bin/(gitoodo|GitoodoService\.app/)|^gitoodo (classifier|dispatcher)( |\$)|/lan-computer-use/(Gitoodo Computer Use\.app/|lcu-agent)"
processes() { pgrep -fl "$running" 2>/dev/null || true; }
helpers() { # service helpers that share the app's keychain group, newest first
  local app id
  for id in "${identifiers[@]}"; do
    printf '%s\n' "$lib/Application Support/$id/bin/GitoodoService.app/Contents/MacOS/gitoodo"
  done
  for app in "${apps[@]+"${apps[@]}"}"; do
    printf '%s\n' "$app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo"
  done
}
keychain_purge_protected() { # data protection keychain items; `security` only reaches the file-based ones
  local helper
  while IFS= read -r helper; do
    [ -x "$helper" ] || continue
    [ "$("$helper" token-purge 2>/dev/null)" = removed ] && return 0
  done < <(helpers)
  return 0
}

# --- Repositories: only what Gitoodo cloned, only when nothing would be lost ---------------

repo_dirs() { # git working trees below the clone and worktree roots
  local root
  for root in "$clone_root" "$worktree_root"; do
    [ -d "$root" ] || continue
    find "$root" -maxdepth 3 -name .git -prune -print 2>/dev/null | sed 's#/\.git$##'
  done | sort -u
}
unsafe_work() { # prints the trees with uncommitted or unpushed work
  local dir
  while IFS= read -r dir; do
    [ -n "$dir" ] || continue
    if ! command -v git >/dev/null 2>&1; then
      printf '%s (git missing, cannot check)\n' "$dir"; continue
    fi
    if [ -n "$(git -C "$dir" status --porcelain 2>/dev/null || echo error)" ]; then
      printf '%s (uncommitted changes)\n' "$dir"
    elif [ -n "$(git -C "$dir" log --branches --not --remotes --oneline -1 2>/dev/null || echo error)" ]; then
      printf '%s (commits not pushed)\n' "$dir"
    fi
  done < <(repo_dirs)
}

# --- Gitoodo's worktrees and branches in the working copies (#771) ------------------------

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
export GIT_TERMINAL_PROMPT=0 GIT_OPTIONAL_LOCKS=0
us=$'\037' # field separator of the worktree records (never part of a path or branch)

real() { (cd "$1" 2>/dev/null && pwd -P) || printf '%s' "$1"; }
checkouts() { # working copies that may hold Gitoodo's worktrees or branches
  local file gitdir root dir
  {
    # Each worker worktree's .git file names its checkout: `gitdir: <checkout>/.git/worktrees/<n>`.
    if [ -d "$worktree_root" ]; then
      find "$worktree_root" -mindepth 2 -maxdepth 4 -name .git -type f 2>/dev/null | while IFS= read -r file; do
        gitdir="$(sed -n 's/^gitdir: *//p' "$file" | head -n 1)"
        [ -n "$gitdir" ] || continue
        case "$gitdir" in /*) ;; *) gitdir="$(dirname "$file")/$gitdir" ;; esac
        gitdir="${gitdir%/worktrees/*}"
        printf '%s\n' "${gitdir%/.git}"
      done
    fi
    # The clones, the copies in the projects folders and the repositories' own paths.
    { printf '%s\n' "$clone_root"; setting_list dispatch.projects_folders; } | while IFS= read -r root; do
      [ -n "$root" ] && [ -d "$root" ] || continue
      find "$root" -maxdepth 7 \( -name node_modules -o -name target -o -name vendor \) -prune \
        -o -name .git -type d -print -prune 2>/dev/null | sed 's#/\.git$##'
    done
    repo_paths
  } | while IFS= read -r dir; do
    [ -n "$dir" ] || continue
    { [ -d "$dir/.git" ] || [ -f "$dir/HEAD" ]; } || continue
    real "$dir"; printf '\n'
  done | sort -u
}
worktrees() { # one record per worktree of checkout $1: main, path, branch, locked, prunable
  git -C "$1" worktree list --porcelain 2>/dev/null | awk -v us="$us" '
    function out() { if (p != "") print (n == 1 ? 1 : 0) us p us b us l us pr; p = "" }
    /^worktree / { out(); n++; p = substr($0, 10); b = ""; l = 0; pr = 0; next }
    /^branch / { b = substr($0, 8); sub(/^refs\/heads\//, "", b); next }
    /^locked/ { l = 1; next }
    /^prunable/ { pr = 1; next }
    END { out() }'
}
issue_branch() { # `<prefix>/<digits>` or `<prefix>/<digits>-…`
  local rest="${1#"$branch_prefix"/}" digits
  [ "$rest" != "$1" ] || return 1
  digits="${rest%%[!0-9]*}"
  [ -n "$digits" ] || return 1
  case "${rest#"$digits"}" in "" | -*) return 0 ;; *) return 1 ;; esac
}
below_root() { # whether path $1 lies below the worktree root
  local root
  for root in "$worktree_root" "$(real "$worktree_root")"; do
    case "$1/" in "${root%/}"/?*) return 0 ;; esac
  done
  return 1
}
gitoodo_worktree() { # marker file in its git folder, or below the root on an issue branch
  local gitdir
  case "$2" in agent-session/*) return 1 ;; esac
  gitdir="$(sed -n 's/^gitdir: *//p' "$1/.git" 2>/dev/null | head -n 1)"
  case "$gitdir" in "" | /*) ;; *) gitdir="$1/$gitdir" ;; esac
  [ -n "$gitdir" ] && [ -f "$gitdir/gitoodo-owner" ] && return 0
  below_root "$1" && issue_branch "$2"
}
unpushed() { # number of commits of $2 (in checkout $1) that no origin branch contains
  git -C "$1" rev-list --count "$2" --not --remotes=origin 2>/dev/null || printf 'unknown'
}
lost_in_worktree() { # why removing worktree $1 would lose work; empty when nothing would
  local status ahead
  if ! status="$(git -C "$1" status --porcelain 2>/dev/null)"; then printf 'cannot check'; return; fi
  if [ -n "$status" ]; then printf 'uncommitted changes'; return; fi
  ahead="$(unpushed "$1" HEAD)"
  [ "$ahead" = 0 ] || printf '%s commits not on origin' "$ahead"
}
clean_checkouts() { # $1 = dry|run, $2 = the checkouts; prints "remove …" and "keep …" lines
  command -v git >/dev/null 2>&1 || return 0
  local co main path branch locked prunable why freed checked ref name ahead
  while IFS= read -r co; do
    freed=""
    while IFS="$us" read -r main path branch locked prunable; do
      [ "$main" = 0 ] || continue
      if [ "$prunable" = 1 ]; then # git worktree prune drops it; its branch is handled below
        printf 'remove  entry     %s (folder already gone) in %s\n' "$path" "$co"
        freed="$freed$branch$us"; continue
      fi
      gitoodo_worktree "$path" "$branch" || continue
      if [ "$locked" = 1 ]; then why="locked"; else why="$(lost_in_worktree "$path")"; fi
      if [ -n "$why" ]; then
        printf 'keep    worktree  %s (%s): %s\n' "$path" "${branch:-detached}" "$why"; continue
      fi
      if [ "$1" = run ] && ! why="$(git -C "$co" worktree remove "$path" 2>&1)"; then
        printf 'keep    worktree  %s (%s): %s\n' "$path" "${branch:-detached}" "$(printf '%s' "$why" | head -n 1)"
        continue
      fi
      printf 'remove  worktree  %s (%s)\n' "$path" "${branch:-detached}"
      freed="$freed$branch$us"
    done < <(worktrees "$co")
    [ "$1" != run ] || git -C "$co" worktree prune 2>/dev/null || true
    # Branches still checked out stay; in a dry run the ones freed above count as gone.
    checked="$us$(worktrees "$co" | cut -d "$us" -f 3 | tr '\n' "$us")"
    while IFS= read -r ref; do
      name="${ref#refs/heads/}"
      issue_branch "$name" || continue
      case "$checked" in
        *"$us$name$us"*) case "$us$freed" in *"$us$name$us"*) ;; *) continue ;; esac ;;
      esac
      ahead="$(unpushed "$co" "$ref")"
      if [ "$ahead" != 0 ]; then
        printf 'keep    branch    %s in %s: %s commits not on origin\n' "$name" "$co" "$ahead"; continue
      fi
      if [ "$1" = run ] && ! git -C "$co" branch -D "$name" >/dev/null 2>&1; then
        printf 'keep    branch    %s in %s: git refused to delete it\n' "$name" "$co"; continue
      fi
      printf 'remove  branch    %s in %s\n' "$name" "$co"
    done < <(git -C "$co" for-each-ref --format='%(refname)' "refs/heads/$branch_prefix/" 2>/dev/null)
  done < <(printf "%s\n" "$2" | sed "/^$/d")
  if [ "$1" = run ] && [ -d "$worktree_root" ]; then # the emptied `<root>/<repo>` folders
    find "$worktree_root" -mindepth 1 -maxdepth 2 -depth -type d -empty -delete 2>/dev/null || true
  fi
  return 0
}
show_cleanup() { # show_cleanup <lines> <heading of the removed> <heading of the kept>
  local removed kept
  removed="$(printf '%s\n' "$1" | sed -n 's/^remove  /  /p')"
  kept="$(printf '%s\n' "$1" | sed -n 's/^keep    /  /p')"
  [ -z "$removed" ] || { say "$2"; printf '%s\n' "$removed"; }
  [ -z "$kept" ] || { say "$3"; printf '%s\n' "$kept"; }
  return 0
}

# The coding assistants and Agent Desktop Gitoodo installed (crates/core/src/worker_setup.rs) are
# the user's tools now and stay; say where they are, so they can go by hand.
assistants="$HOME/.local/share/gitoodo/assistants"
assistants_note() {
  present "$assistants" || return 0
  say "kept the coding assistants and Agent Desktop that Gitoodo installed; they work without it:"
  printf '  %s (launchers in %s)\n' "$assistants" "$HOME/.local/bin"
  return 0
}

remains() {
  local path label
  for path in "${apps[@]+"${apps[@]}"}" "${links[@]+"${links[@]}"}" "${files[@]}"; do
    present "$path" && printf '  file      %s\n' "$path"
  done
  for label in "${labels[@]}"; do loaded "$label" && printf '  service   %s\n' "$label"; done
  keychain_left | sed 's/^/  keychain  service /'
  processes | sed 's/^/  process   /'
  for path in "$clone_root" "$worktree_root"; do
    present "$path" && printf '  repos     %s\n' "$path"
  done
  return 0
}

checkout_headings=("removing Gitoodo's worktrees and branches from the working copies:"
  "kept these, because removing them would lose work:")
# Test hook (scripts/uninstall-keep-repos.test.sh): only the working-copy step, nothing else.
if [ "${GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY:-}" = 1 ]; then
  if [ "$mode" = "dry" ]; then
    show_cleanup "$(clean_checkouts dry "$(checkouts)")" "would remove from the working copies:" "would keep there (work not saved):"
  else
    show_cleanup "$(clean_checkouts run "$(checkouts)")" "${checkout_headings[@]}"
  fi
  exit 0
fi

if [ "$mode" = "check" ] || [ "$mode" = "dry" ]; then
  left="$(remains)"
  cleanup=""
  [ "$mode" = "check" ] || cleanup="$(clean_checkouts dry "$(checkouts)")"
  if [ -z "$left" ] && [ -z "$cleanup" ]; then say "nothing of Gitoodo is left on this Mac"; exit 0; fi
  if [ "$mode" = "check" ]; then say "still present:"; printf '%s\n' "$left"; exit 1; fi
  removable="$(printf '%s\n' "$left" | grep -v '^  repos ' || true)"
  [ -n "$removable" ] && { say "would remove:"; printf '%s\n' "$removable"; }
  show_cleanup "$cleanup" "would remove from the working copies (with any repository choice):" \
    "would keep there (work not saved):"
  repo_roots="$(printf '%s\n' "$left" | grep '^  repos ' || true)"
  if [ -n "$repo_roots" ]; then
    case "$repos" in
      keep) say "would keep the repositories (--keep-repos):" ;;
      purge) say "would remove the repositories, unless they hold work that is not saved (--purge-repos):" ;;
      *) say "would ask before removing (or follow --purge-repos / --keep-repos):" ;;
    esac
    printf '%s\n' "$repo_roots"
    unsafe="$(unsafe_work)"
    [ "$repos" = keep ] || [ -z "$unsafe" ] || { say "would keep in any case (work not saved):"; printf '%s\n' "$unsafe" | sed 's/^/  /'; }
  fi
  assistants_note
  exit 0
fi

# --- Remove ---------------------------------------------------------------------------------

ask() { # ask "question" → 0 for yes; no terminal or --yes → no
  [ "$assume_yes" = 1 ] && return 1
  [ -r /dev/tty ] || return 1
  local answer
  printf 'gitoodo: %s [y/N] ' "$1" >/dev/tty
  read -r answer </dev/tty || return 1
  case "$answer" in y | Y | yes | j | J | ja) return 0 ;; *) return 1 ;; esac
}

say "stopping Gitoodo"
for id in "${identifiers[@]}"; do
  osascript -e "tell application id \"$id\" to quit" >/dev/null 2>&1 || true
done
# The services are login items of the app (macOS 13+): unregister them the documented way
# (SMAppService.unregister, through the app's own CLI) so they leave System Settings › Login
# Items. Older apps remove their launchd agents the same way. Deleting the app below would end
# them as well; the bootout after it covers an app that is already gone.
for app in "${apps[@]+"${apps[@]}"}"; do
  [ -x "$app/Contents/MacOS/gitoodo" ] || continue
  "$app/Contents/MacOS/gitoodo" service uninstall all >/dev/null 2>&1 </dev/null || true
done
for label in "${labels[@]}"; do
  launchctl bootout "gui/$(id -u)/$label" >/dev/null 2>&1 || true
done
for _ in $(seq 20); do [ -z "$(processes)" ] && break; sleep 0.5; done
pkill -f "$running" 2>/dev/null || true
sleep 0.5
pkill -9 -f "$running" 2>/dev/null || true

say "removing the stored tokens"
keychain_purge_protected
keychain_remove

# Read from the settings before they go: which working copies hold Gitoodo's worktrees.
known_checkouts="$(checkouts)"

say "removing the app, the command and all Gitoodo data"
for path in "${apps[@]+"${apps[@]}"}" "${links[@]+"${links[@]}"}" "${files[@]}"; do
  present "$path" && { rm -rf "$path" 2>/dev/null || true; }
done
for id in "${identifiers[@]}"; do
  defaults delete "$id" >/dev/null 2>&1 || true
  tccutil reset All "$id" >/dev/null 2>&1 || true
done
tccutil reset All "$lcu_bundle" >/dev/null 2>&1 || true

if [ -n "$(repo_dirs)" ] && [ "$repos" = "ask" ]; then
  say "Gitoodo cloned repositories to $clone_root and keeps worker worktrees in $worktree_root."
  if ask "remove them as well (work that is not saved is always kept)?"; then repos="purge"; else repos="keep"; fi
fi
# With either choice the workers' worktrees and branches leave the working copies (#771).
show_cleanup "$(clean_checkouts run "$known_checkouts")" "${checkout_headings[@]}"
kept_repos=1
if [ "$repos" = "purge" ]; then
  unsafe="$(unsafe_work)"
  if [ -n "$unsafe" ]; then
    say "kept the repositories, because they hold work that is not saved:"
    printf '%s\n' "$unsafe" | sed 's/^/  /'
    say "push or remove that work, then run the uninstaller again with --purge-repos"
  else
    kept_repos=0
    for root in "$worktree_root" "$clone_root"; do
      present "$root" && { rm -rf "$root" 2>/dev/null || true; }
    done
    # The default parent (~/gitoodo) goes too once it is empty.
    rmdir "$HOME/gitoodo" 2>/dev/null || true
    # Your own checkouts forget the worktrees that went with the root.
    while IFS= read -r co; do
      if [ -n "$co" ] && [ -d "$co" ]; then git -C "$co" worktree prune 2>/dev/null || true; fi
    done <<<"$known_checkouts"
  fi
fi

left="$(remains)"
if [ "$kept_repos" = 1 ]; then
  left="$(printf '%s\n' "$left" | grep -v '^  repos ' || true)"
fi
assistants_note
if [ -z "$left" ]; then
  say "Gitoodo is removed; nothing is left on this Mac"
  if [ "$kept_repos" = 1 ] && { present "$clone_root" || present "$worktree_root"; }; then
    say "kept the repositories in $clone_root and $worktree_root"
  fi
  exit 0
fi
say "removed, but these are still present:"
printf '%s\n' "$left"
exit 1
