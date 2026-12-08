# shellcheck shell=sh
dependency_group=""
if [ -f pyproject.toml ]; then
  dependency_group="$(python3 -I -c '
import tomllib
with open("pyproject.toml", "rb") as f:
    project = tomllib.load(f).get("project", {})
extras = project.get("optional-dependencies", {})
extra = next((key for key in ("test", "tests", "testing") if key in extras), "")
if extra:
    print(extra)
elif project.get("dependencies"):
    print(".")
')"
fi
if [ -f uv.lock ] && command -v uv >/dev/null 2>&1; then
  echo "==> uv sync --frozen"
  set -- uv sync --frozen
  case "$dependency_group" in
    "" | .) ;;
    *) set -- "$@" --extra "$dependency_group" ;;
  esac
  "$@"
  py=".venv/bin/python"
elif [ -f poetry.lock ] && command -v poetry >/dev/null 2>&1; then
  echo "==> poetry install --no-interaction"
  set -- poetry install --no-interaction
  case "$dependency_group" in
    "" | .) ;;
    *) set -- "$@" --extras "$dependency_group" ;;
  esac
  "$@"
  py="poetry run python"
else
  if [ ! -x .venv/bin/python ]; then
    echo "==> python3 -m venv .venv"
    python3 -m venv .venv
  fi
  py=".venv/bin/python"
  for req in requirements.txt requirements-dev.txt; do
    if [ -f "$req" ]; then
      echo "==> $py -m pip install -r $req"
      "$py" -m pip install -q -r "$req"
    fi
  done
  case "$dependency_group" in
    "") ;;
    .) "$py" -m pip install -q -e . ;;
    *) "$py" -m pip install -q -e ".[$dependency_group]" ;;
  esac
fi
