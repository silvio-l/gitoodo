#!/usr/bin/env python3
"""Writes the Homebrew cask and the winget manifests of a release from its releases.json.

Usage: python3 scripts/package-managers.py <releases.json> [out]   (default out: target/release/packages)

Writes, ready to copy into the respective repository (docs/release.md, "Homebrew and winget"):
  <out>/homebrew/Casks/gitoodo.rb                       -> the tap silvio-l/homebrew-gitoodo
  <out>/winget/manifests/g/Gitoodo/Gitoodo/<version>/*  -> a pull request to microsoft/winget-pkgs

The cask is packaging/homebrew/gitoodo.rb with `version` and `sha256` of `downloads.mac`. The winget
manifests (schema 1.9.0, one version, installer and default-locale file) describe the per-user NSIS
setup (`downloads.windowsSetup`), the installer Windows users get while the MSIX is unsigned.
Nothing is published here. Standard library only.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CASK_TEMPLATE = ROOT / "packaging" / "homebrew" / "gitoodo.rb"
# No identifier from a person's name (scripts/check-identifier.py); same as the cask's token.
WINGET_ID = "Gitoodo.Gitoodo"
WINGET_SCHEMA = "1.9.0"
# The installer's publisher (tauri.conf.json `bundle.publisher`, shown under Settings -> Apps).
PUBLISHER = "Silvio Lindstedt"
REPO = "https://github.com/silvio-l/gitoodo"
# Same wording as the cask's `desc`.
SHORT_DESCRIPTION = "Orchestrator for AI coding agents, driven by issues and pull requests"
DESCRIPTION = (
    "Gitoodo runs coding agents (Claude Code, Codex, Gemini CLI) against the issues of your "
    "repositories on Forgejo, Gitea, GitHub or GitLab: a ready issue gets an agent in its own "
    "worktree, questions of the agent appear as answer cards, and the pull request is merged "
    "after the repository's checks."
)
SHA = re.compile(r"^[0-9a-f]{64}$")
VERSION = re.compile(r"^\d+\.\d+\.\d+$")


def fail(message: str) -> None:
    sys.exit(f"package-managers: {message}")


def download(manifest: dict, key: str, kind: str) -> dict:
    entry = manifest.get("downloads", {}).get(key)
    if not isinstance(entry, dict):
        fail(f"releases.json has no downloads.{key}")
    for field in ("file", "url", "sha256"):
        if not isinstance(entry.get(field), str):
            fail(f"downloads.{key}.{field} missing")
    if entry.get("kind") != kind:
        fail(f"downloads.{key} is {entry.get('kind')!r}, expected {kind!r}")
    if not SHA.match(entry["sha256"]):
        fail(f"downloads.{key}.sha256 is not a lowercase SHA-256")
    if not entry["url"].startswith("https://github.com/"):
        fail(f"downloads.{key}.url must be the GitHub release asset itself")
    return entry


def cask(version: str, mac: dict) -> str:
    text = CASK_TEMPLATE.read_text(encoding="utf-8")
    url = re.search(r'url "([^"]+)"', text)
    if url is None:
        fail("no url in the cask template")
    expected = url.group(1).replace("#{version}", version)
    if expected != mac["url"]:
        fail(f"cask url {expected} differs from downloads.mac.url {mac['url']}")
    if not mac.get("signed") or not mac.get("notarized"):
        fail("downloads.mac must be signed and notarized (Homebrew needs Gatekeeper to pass)")
    text, n_version = re.subn(r'^  version "[^"]*"$', f'  version "{version}"', text, flags=re.M)
    text, n_sha = re.subn(r'^  sha256 "[^"]*"$', f'  sha256 "{mac["sha256"]}"', text, flags=re.M)
    if n_version != 1 or n_sha != 1:
        fail("cask template needs exactly one version and one sha256 line")
    # The template's header explains the unpublished state; the tap gets a short one.
    body = text[text.index('cask "gitoodo" do') :]
    header = (
        "# Gitoodo for macOS (Apple silicon). Written by scripts/package-managers.py from the release's\n"
        f"# releases.json; source: {REPO}/blob/main/packaging/homebrew/gitoodo.rb\n"
    )
    return header + body


def yaml_scalar(value: str) -> str:
    # Plain scalars where safe, else single-quoted (YAML escapes ' as '').
    if re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9 ._/:+()-]*", value) and not value.endswith(":"):
        return value
    return "'" + value.replace("'", "''") + "'"


def winget(version: str, setup: dict, release_url: str) -> dict[str, str]:
    head = f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.{{}}.{WINGET_SCHEMA}.schema.json\n"
    common = f"PackageIdentifier: {WINGET_ID}\nPackageVersion: {version}\n"
    tags = ["coding-agents", "claude-code", "forgejo", "gitea", "github", "gitlab", "orchestrator"]
    files = {
        f"{WINGET_ID}.yaml": head.format("version")
        + common
        + f"DefaultLocale: en-US\nManifestType: version\nManifestVersion: {WINGET_SCHEMA}\n",
        f"{WINGET_ID}.installer.yaml": head.format("installer")
        + common
        + "InstallerType: nullsoft\n"
        + "Scope: user\n"
        + "InstallModes:\n- interactive\n- silent\n"
        + "UpgradeBehavior: install\n"
        + "MinimumOSVersion: 10.0.0.0\n"
        + "Installers:\n"
        + "- Architecture: x64\n"
        + f"  InstallerUrl: {setup['url']}\n"
        + f"  InstallerSha256: {setup['sha256'].upper()}\n"
        + f"ManifestType: installer\nManifestVersion: {WINGET_SCHEMA}\n",
        f"{WINGET_ID}.locale.en-US.yaml": head.format("defaultLocale")
        + common
        + "PackageLocale: en-US\n"
        + f"Publisher: {yaml_scalar(PUBLISHER)}\n"
        + f"PublisherUrl: {REPO}\n"
        + f"PublisherSupportUrl: {REPO}/issues\n"
        + "PrivacyUrl: https://gitoodo.com/privacy/\n"
        + "PackageName: Gitoodo\n"
        + "PackageUrl: https://gitoodo.com/\n"
        + "License: MIT\n"
        + f"LicenseUrl: {REPO}/blob/main/LICENSE\n"
        + f"ShortDescription: {yaml_scalar(SHORT_DESCRIPTION)}\n"
        + f"Description: {yaml_scalar(DESCRIPTION)}\n"
        + "Moniker: gitoodo\n"
        + "Tags:\n"
        + "".join(f"- {t}\n" for t in tags)
        + f"ReleaseNotesUrl: {release_url}\n"
        + f"ManifestType: defaultLocale\nManifestVersion: {WINGET_SCHEMA}\n",
    }
    return files


def main() -> None:
    if len(sys.argv) not in (2, 3):
        fail("usage: package-managers.py <releases.json> [out]")
    manifest = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    out = Path(sys.argv[2]) if len(sys.argv) == 3 else ROOT / "target" / "release" / "packages"
    version = manifest.get("version")
    if not isinstance(version, str) or not VERSION.match(version):
        fail(f"version {version!r} is not X.Y.Z")
    mac = download(manifest, "mac", "dmg")
    setup = download(manifest, "windowsSetup", "nsis")
    release_url = manifest.get("releaseUrl") or f"{REPO}/releases/tag/v{version}"

    cask_path = out / "homebrew" / "Casks" / "gitoodo.rb"
    cask_path.parent.mkdir(parents=True, exist_ok=True)
    cask_path.write_text(cask(version, mac), encoding="utf-8")

    winget_dir = out / "winget" / "manifests" / "g" / "Gitoodo" / "Gitoodo" / version
    winget_dir.mkdir(parents=True, exist_ok=True)
    for name, text in winget(version, setup, release_url).items():
        (winget_dir / name).write_text(text, encoding="utf-8")

    print(f"package-managers: {version} -> {cask_path.relative_to(out)}, {winget_dir.relative_to(out)}")


if __name__ == "__main__":
    main()
