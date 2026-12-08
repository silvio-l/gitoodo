# shellcheck shell=sh
# Gitoodo gate checks. Your own checks go into .gitoodo/gate.sh: when it exists, only it runs.
# Otherwise this step finds the project by its files and runs its usual install and test
# commands. A tool the runner lacks fails the check on purpose and says how to fix it.
set -eu
gate_say() { printf '%s\n' "$@"; }
gate_step() { printf '\n==> %s\n' "$*"; }
gate_missing() {
  if [ "${GITHUB_ACTIONS:-}" = true ]; then
    gate_say "::error title=Gitoodo gate::The runner has no '$1', which this $2 project needs."
  fi
  gate_say "" \
    "Gitoodo gate: the runner has no '$1', which this $2 project needs." \
    "The check fails on purpose, so that no change merges unchecked. Fix it one of these ways:" \
    "  1. $GATE_FIX" \
    "  2. Install '$1' in a step before \"Checks\" in $GATE_FILE." \
    "  3. Put your own checks into .gitoodo/gate.sh; this step then runs only that file." \
    "Then push again or start the check again from the pull request."
  exit 1
}
gate_need() {
  for gate_tool in "$@"; do
    command -v "$gate_tool" >/dev/null 2>&1 || gate_missing "$gate_tool" "$gate_kind"
  done
}
gate_found=''
if [ -f .gitoodo/gate.sh ]; then
  gate_step "sh .gitoodo/gate.sh"
  sh .gitoodo/gate.sh
  gate_found=own
fi

if [ -z "$gate_found" ] && [ -f package.json ]; then
  gate_kind=Node.js
  gate_found="$gate_found $gate_kind"
  gate_need node
  if [ -f pnpm-lock.yaml ]; then gate_pm=pnpm gate_install='install --frozen-lockfile'
  elif [ -f yarn.lock ]; then gate_pm=yarn gate_install='install --frozen-lockfile'
  elif [ -f bun.lock ] || [ -f bun.lockb ]; then gate_pm=bun gate_install='install --frozen-lockfile'
  elif [ -f package-lock.json ] || [ -f npm-shrinkwrap.json ]; then gate_pm=npm gate_install=ci
  else gate_pm=npm gate_install=install
  fi
  gate_run=$gate_pm
  if ! command -v "$gate_pm" >/dev/null 2>&1; then
    case $gate_pm in
      pnpm | yarn) if command -v corepack >/dev/null 2>&1; then gate_run="corepack $gate_pm"; fi ;;
    esac
    if [ "$gate_run" = "$gate_pm" ]; then gate_missing "$gate_pm" "$gate_kind"; fi
  fi
  gate_step "$gate_run $gate_install"
  # shellcheck disable=SC2086 # the install words split on purpose
  $gate_run $gate_install
  # The scripts the project declares, in this order; npm's placeholder test script is no check.
  for gate_script in lint typecheck test build; do
    if node -e 'const s = (require("./package.json").scripts || {})[process.argv[1]];
      process.exit(s && !/no test specified/.test(s) ? 0 : 1)' "$gate_script"; then
      gate_step "$gate_run run $gate_script"
      $gate_run run "$gate_script"
    fi
  done
fi

if [ "$gate_found" != own ]; then
  if [ -f Cargo.toml ]; then
    gate_kind=Rust
    gate_found="$gate_found $gate_kind"
    gate_need cargo
    gate_locked=''
    if [ -f Cargo.lock ]; then gate_locked=--locked; fi
    gate_step "cargo test --workspace $gate_locked"
    cargo test --workspace $gate_locked
  fi
  if [ -f go.mod ]; then
    gate_kind=Go
    gate_found="$gate_found $gate_kind"
    gate_need go
    gate_step "go vet ./..."
    go vet ./...
    gate_step "go test ./..."
    go test ./...
  fi
  if [ -f pyproject.toml ] || [ -f requirements.txt ] || [ -f setup.py ]; then
    gate_kind=Python
    gate_found="$gate_found $gate_kind"
    if [ -f uv.lock ]; then
      gate_need uv
      gate_step "uv sync --frozen"
      uv sync --frozen
      gate_py='uv run python'
    elif [ -f poetry.lock ]; then
      gate_need poetry
      gate_step "poetry install"
      poetry install --no-interaction
      gate_py='poetry run python'
    else
      gate_need python3
      gate_step "python3 -m venv .gate-venv"
      python3 -m venv .gate-venv || gate_missing python3-venv "$gate_kind"
      gate_py=.gate-venv/bin/python
      for gate_req in requirements.txt requirements-dev.txt; do
        if [ -f "$gate_req" ]; then
          gate_step "pip install -r $gate_req"
          $gate_py -m pip install -q -r "$gate_req"
        fi
      done
      if [ -f setup.py ] || grep -q '^\[build-system\]' pyproject.toml 2>/dev/null; then
        gate_step "pip install ."
        $gate_py -m pip install -q .
      fi
    fi
    if $gate_py -c 'import pytest' >/dev/null 2>&1; then
      gate_step "python -m pytest"
      # Exit code 5: no tests collected, which is no failure of the change.
      $gate_py -m pytest || [ $? -eq 5 ]
    else
      gate_step "python -m unittest discover"
      $gate_py -m unittest discover
    fi
  fi
  if [ -f pom.xml ]; then
    gate_kind=Maven
    gate_found="$gate_found $gate_kind"
    if [ -f mvnw ]; then gate_mvn='sh mvnw'; else gate_need mvn; gate_mvn=mvn; fi
    gate_need java
    gate_step "$gate_mvn -B verify"
    $gate_mvn -B verify
  elif [ -f build.gradle ] || [ -f build.gradle.kts ] || [ -f settings.gradle ] || [ -f settings.gradle.kts ]; then
    gate_kind=Gradle
    gate_found="$gate_found $gate_kind"
    if [ -f gradlew ]; then gate_gradle='sh gradlew'; else gate_need gradle; gate_gradle=gradle; fi
    gate_need java
    gate_step "$gate_gradle check"
    $gate_gradle check
  fi
  gate_dotnet=''
  for gate_proj in ./*.sln ./*.slnx ./*.csproj ./*.fsproj; do
    if [ -e "$gate_proj" ]; then gate_dotnet=yes; fi
  done
  if [ -n "$gate_dotnet" ]; then
    gate_kind=.NET
    gate_found="$gate_found $gate_kind"
    gate_need dotnet
    gate_step "dotnet test"
    dotnet test
  fi
  if [ -f Gemfile ]; then
    gate_kind=Ruby
    gate_found="$gate_found $gate_kind"
    gate_need bundle
    gate_step "bundle install"
    bundle install
    if [ -f Rakefile ]; then
      gate_step "bundle exec rake"
      bundle exec rake
    fi
  fi
  if [ -f composer.json ]; then
    gate_kind=PHP
    gate_found="$gate_found $gate_kind"
    gate_need composer
    gate_step "composer install"
    composer install --no-interaction
    if grep -q '"test"' composer.json; then
      gate_step "composer test"
      composer test
    fi
  fi
  if [ -z "$gate_found" ] && [ -f Makefile ]; then
    for gate_target in check test; do
      if grep -q "^$gate_target:" Makefile; then
        gate_kind=Make
        gate_need make
        gate_found=" Make"
        gate_step "make $gate_target"
        make "$gate_target"
        break
      fi
    done
  fi
fi

if [ -z "$gate_found" ]; then
  gate_note="No project files this check knows (package.json, Cargo.toml, go.mod, pyproject.toml, pom.xml, Gemfile, ...) and no .gitoodo/gate.sh: nothing was checked."
  if [ "${GITHUB_ACTIONS:-}" = true ]; then gate_say "::warning title=Gitoodo gate::$gate_note"; fi
  gate_say "Gitoodo gate: $gate_note" "Put your project's checks into .gitoodo/gate.sh."
elif [ "$gate_found" != own ]; then
  gate_say "" "Gitoodo gate: checked$gate_found."
fi
