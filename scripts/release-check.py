#!/usr/bin/env python3
"""Release checks shared by the fastlane lanes and the GitHub release workflow (docs/release.md,
"Releasing with fastlane"). Standard library only; every check fails closed (exit 1 with the
reasons, nothing printed as success on doubt).

Usage:
  release-check.py tree <tag> [--root DIR]
      <tag> is vX.Y.Z; Cargo workspace, package.json and src-tauri/tauri.conf.json carry X.Y.Z;
      CHANGELOG.md has a non-empty "## [X.Y.Z] - YYYY-MM-DD" section.
  release-check.py notes <version> [--root DIR] [--repo OWNER/NAME]
      prints the CHANGELOG section of <version> (the release notes). Over GitHub's limit for a
      release body (125,000 characters) it prints a short form: headings and free lines, each
      entry cut to its lead, and a link to the full CHANGELOG.md at the tag of OWNER/NAME.
  release-check.py dist <dir> <tag> [--repo OWNER/NAME] [--partial]
      the release folder (target/release/dist, or a downloaded release) is complete and intact:
      releases.json names <tag>; every file in its "assets" is present with the listed size and
      SHA-256; every non-script asset has a matching .sha256; no file is missing or extra; every
      URL of the manifest points at <tag> of OWNER/NAME (default: GITHUB_REPOSITORY, else the
      manifest's own releaseUrl); the macOS download is signed and notarized.
      --partial: exit 3 instead of 1 when files are only missing (an upload still in progress).
  release-check.py expected <releases.json>
      prints every file name a complete release holds (assets, their .sha256, releases.json),
      one per line, sorted: what a GitHub release must list before it is downloaded and checked.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import sys
from pathlib import Path

SEMVER = re.compile(r"^v(\d+\.\d+\.\d+)$")
SCRIPTS = (".sh", ".ps1")


class Problems(list):
    def fail(self, code: int = 1) -> None:
        if self:
            for p in self:
                print(f"release-check: {p}", file=sys.stderr)
            sys.exit(code)


def version_of(tag: str) -> str:
    m = SEMVER.match(tag)
    if not m:
        sys.exit(f"release-check: not a release tag (vX.Y.Z): {tag!r}")
    return m.group(1)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def changelog_section(root: Path, version: str) -> str | None:
    text = (root / "CHANGELOG.md").read_text(encoding="utf-8")
    m = re.search(rf"^## \[{re.escape(version)}\] - \d{{4}}-\d{{2}}-\d{{2}}[ \t]*\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not m or not re.sub(r"^###.*$", "", m.group(1), flags=re.M).strip():
        return None
    return m.group(1).strip() + "\n"


def cmd_tree(tag: str, root: Path) -> None:
    version = version_of(tag)
    problems = Problems()
    cargo = (root / "Cargo.toml").read_text()
    m = re.search(r'^\[workspace\.package\][^\[]*?^version = "([^"]+)"', cargo, re.M | re.S)
    found = {
        "Cargo.toml [workspace.package]": m.group(1) if m else None,
        "package.json": json.loads((root / "package.json").read_text()).get("version"),
        "src-tauri/tauri.conf.json": json.loads((root / "src-tauri/tauri.conf.json").read_text()).get("version"),
    }
    for where, got in found.items():
        if got != version:
            problems.append(f"{where} has {got!r}, the tag says {version!r}")
    if changelog_section(root, version) is None:
        problems.append(f'CHANGELOG.md has no non-empty "## [{version}] - YYYY-MM-DD" section')
    problems.fail()
    print(f"release-check: tree ok for {tag}")


NOTES_MAX = 125_000  # GitHub rejects a longer release body (HTTP 422)
NOTES_LEAD = 80


def fit_notes(text: str, link: str, limit: int = NOTES_MAX) -> str:
    """text unchanged when GitHub takes it, else a short form that fits: free lines and headings,
    each top-level "- " entry cut to its lead (up to the first ": " or NOTES_LEAD characters),
    continuation lines dropped, a line pointing to the full text. Still too long: headings with counts."""
    if len(text) <= limit:
        return text
    tail = f"\nThis list is shortened. The full notes are in [the changelog]({link}).\n"
    out: list[str] = []
    heads: list[list] = []
    entry = False
    for line in text.splitlines():
        if line.startswith("- "):
            item = line[2:].strip()
            cut = item.find(": ")
            if 0 < cut <= NOTES_LEAD:
                lead = item[:cut]
            elif len(item) <= NOTES_LEAD:
                lead = item
            else:
                lead = item[:NOTES_LEAD].rsplit(" ", 1)[0] + " …"
            out.append("- " + lead)
            if heads:
                heads[-1][1] += 1
            entry = True
        elif line[:1] in (" ", "\t") and entry:
            continue
        else:
            entry = False
            out.append(line)
            if line.startswith("#"):
                heads.append([line, 0])
    short = "\n".join(out).strip() + "\n" + tail
    if len(short) <= limit:
        return short
    return ("\n".join(f"{h}\n\n{n} entries\n" for h, n in heads) + tail)[:limit]


def cmd_notes(version: str, root: Path, repo: str | None) -> None:
    notes = changelog_section(root, version)
    if notes is None:
        sys.exit(f'release-check: CHANGELOG.md has no non-empty "## [{version}] - YYYY-MM-DD" section')
    link = f"https://github.com/{repo}/blob/v{version}/CHANGELOG.md" if repo else "CHANGELOG.md"
    sys.stdout.write(fit_notes(notes, link))


def expected_names(manifest: dict) -> set[str]:
    names = {"releases.json"}
    for a in manifest.get("assets") or []:
        name = str(a.get("file", ""))
        names.add(name)
        if not name.endswith(SCRIPTS):
            names.add(f"{name}.sha256")
    return names


def cmd_expected(path: Path) -> None:
    print("\n".join(sorted(expected_names(json.loads(path.read_text())))))


def cmd_dist(folder: Path, tag: str, repo: str | None, partial: bool) -> None:
    version = version_of(tag)
    problems, missing = Problems(), Problems()
    manifest_path = folder / "releases.json"
    if not manifest_path.is_file():
        print("release-check: releases.json is missing", file=sys.stderr)
        sys.exit(3 if partial else 1)
    m = json.loads(manifest_path.read_text())
    if m.get("version") != version or m.get("tag") != tag:
        problems.append(f"releases.json is {m.get('tag')!r}/{m.get('version')!r}, expected {tag}")
    if not repo:
        rel = str(m.get("releaseUrl", ""))
        hit = re.match(r"^https://github\.com/([^/]+/[^/]+)/releases/tag/", rel)
        repo = hit.group(1) if hit else None
    if not repo:
        problems.append("no repository (set --repo or GITHUB_REPOSITORY)")
    prefix = f"https://github.com/{repo}/releases/download/{tag}/"
    latest = f"https://github.com/{repo}/releases/latest/download/"

    assets = m.get("assets") or []
    if not assets:
        problems.append("releases.json lists no assets")
    want = expected_names(m)
    for a in assets:
        name = a.get("file", "")
        if not name or "/" in name or name.startswith("."):
            problems.append(f"bad asset name {name!r}")
            continue
        if a.get("url") != prefix + name:
            problems.append(f"{name}: url {a.get('url')!r} is not {prefix + name}")
        path = folder / name
        if not path.is_file():
            missing.append(f"{name} is missing")
            continue
        if path.stat().st_size != a.get("size"):
            problems.append(f"{name}: size {path.stat().st_size} != {a.get('size')} in releases.json")
        digest = sha256(path)
        if digest != a.get("sha256"):
            problems.append(f"{name}: SHA-256 differs from releases.json")
        side = folder / f"{name}.sha256"
        if side.is_file():
            words = side.read_text().split()
            if not words or words[0] != digest:
                problems.append(f"{side.name} does not match {name}")
        elif not name.endswith(SCRIPTS):
            missing.append(f"{side.name} is missing")

    by_file = {a.get("file"): a for a in assets}
    downloads = m.get("downloads") or {}
    for key, d in downloads.items():
        f = d.get("file")
        if f not in by_file or d.get("sha256") != by_file[f].get("sha256") or d.get("url") != prefix + str(f):
            problems.append(f"downloads.{key} ({f}) does not match its asset")
        inst = d.get("appInstaller")
        if inst and inst.get("url") != latest + str(inst.get("file")):
            problems.append(f"downloads.{key}.appInstaller url is not {latest}{inst.get('file')}")
    mac = downloads.get("mac")
    if not mac:
        problems.append("downloads.mac is missing")
    elif not (mac.get("signed") and mac.get("notarized")):
        problems.append("downloads.mac is not signed and notarized")
    if "Gitoodo-macos-arm64.zip" not in by_file:
        problems.append("Gitoodo-macos-arm64.zip (install.sh) is not an asset")
    for script in ("install.sh", "uninstall.sh", "install.ps1", "uninstall.ps1"):
        if script not in by_file:
            problems.append(f"{script} is not an asset")

    present = {p.name for p in folder.iterdir() if p.is_file() and not p.name.startswith(".")}
    for extra in sorted(present - want):
        problems.append(f"{extra} is not part of releases.json")

    problems.fail()
    if missing:
        missing.fail(3 if partial else 1)
    print(f"release-check: {len(want)} files ok for {tag} ({', '.join(sorted(downloads))})")


def main(argv: list[str]) -> None:
    def opt(name: str, default: str | None = None) -> str | None:
        if name in argv:
            i = argv.index(name)
            if i + 1 >= len(argv):
                sys.exit(f"release-check: {name} needs a value")
            value = argv[i + 1]
            del argv[i : i + 2]
            return value
        return default

    root = Path(opt("--root", str(Path(__file__).resolve().parent.parent)))
    repo = opt("--repo", os.environ.get("GITHUB_REPOSITORY") or None)
    partial = "--partial" in argv
    if partial:
        argv.remove("--partial")
    match argv:
        case ["tree", tag]:
            cmd_tree(tag, root)
        case ["notes", version]:
            cmd_notes(version.removeprefix("v"), root, repo)
        case ["expected", path]:
            cmd_expected(Path(path))
        case ["dist", folder, tag]:
            cmd_dist(Path(folder), tag, repo, partial)
        case _:
            print(__doc__, file=sys.stderr)
            sys.exit(2)


if __name__ == "__main__":
    main(sys.argv[1:])
