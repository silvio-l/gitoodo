#!/usr/bin/env python3
"""List interactive elements and headings without a test id in the live accessibility tree.

Needs the test access build running (docs/test-access.md) and Agent Desktop (`agent-desktop`;
env `GITOODO_AGENT_DESKTOP` names the executable, default `agent-desktop` on PATH) with
Accessibility permission for the terminal. In that build every element with a `data-testid` also
carries it as its DOM id, which the tree reports as the element's `native_id` (`ax_dom_identifier`),
so an interactive element of the web view without a test-id-shaped DOM id has none. Checks the
screen that is currently open in the app's focused (else first visible) window; run it once per
screen. Reads only, never clicks or types.
Exit code 1 if any element is missing one, 2 if the tree cannot be read.
"""

import json
import os
import shlex
import subprocess
import sys

APP = sys.argv[1] if len(sys.argv) > 1 else "Gitoodo Test"
DESKTOP = shlex.split(os.environ.get("GITOODO_AGENT_DESKTOP", "agent-desktop"))
# Agent Desktop roles that must never be left without a test id inside the web view.
ROLES = {
    "button", "link", "tab", "textfield", "searchfield", "checkbox", "radiobutton", "switch",
    "combobox", "popupbutton", "menubutton", "menuitem", "slider", "disclosure", "stepper",
    "incrementor", "heading",
}  # fmt: skip
# Deepest tree Agent Desktop reads at once.
DEPTH = "50"


def call(*args: str) -> dict:
    try:
        run = subprocess.run([*DESKTOP, *args], capture_output=True, text=True, check=False)
    except OSError as err:
        print(f"cannot run {DESKTOP[0]!r} (set GITOODO_AGENT_DESKTOP): {err}")
        sys.exit(2)
    try:
        reply = json.loads(run.stdout)
    except json.JSONDecodeError:
        reply = {"ok": False, "error": {"message": run.stderr or run.stdout}}
    if not reply.get("ok"):
        print(f"cannot read {APP!r}: {reply.get('error', {}).get('message', '')}")
        sys.exit(2)
    return reply["data"]


def window() -> str:
    windows = [w for w in call("list-windows", "--app", APP) if w.get("visible")]
    windows.sort(key=lambda w: not w.get("is_focused"))
    if not windows:
        print(f"no visible window of {APP!r}")
        sys.exit(2)
    return windows[0]["id"]


def web_areas(node: dict) -> list[dict]:
    if node.get("role") == "webarea":
        return [node]
    return [area for child in node.get("children", []) for area in web_areas(child)]


def test_id(node: dict) -> str | None:
    native = node.get("native_id") or {}
    if native.get("kind") != "ax_dom_identifier":
        return None
    ident = native.get("value", "")
    # Test ids read `<screen>-<element>`; generated ids (React useId) have no dash or start with a marker.
    return ident if "-" in ident and ident[0] not in ":«_" else None


def describe(node: dict) -> str:
    native = (node.get("native_id") or {}).get("value")
    text = f'{node.get("role")} "{node.get("name", "")}"'
    return f"{text} #{native}" if native else text


def missing(node: dict, found: list[str]) -> list[str]:
    if node.get("role") in ROLES and test_id(node) is None:
        found.append(describe(node))
    for child in node.get("children", []):
        missing(child, found)
    return found


def main() -> None:
    data = call("snapshot", "--app", APP, "--window-id", window(), "--max-depth", DEPTH, "--timeout-ms", "15000")
    # Before the web view has loaded, only the window chrome is visible; that is not a pass.
    areas = web_areas(data.get("tree", {}))
    if not areas:
        print(f"the web view of {APP!r} has not loaded yet")
        sys.exit(2)
    lines = [line for area in areas for line in missing(area, [])]
    for line in lines:
        print(f"missing test id: {line}")
    print(f"{len(lines)} element(s) without a test id")
    sys.exit(1 if lines else 0)


if __name__ == "__main__":
    main()
