#!/usr/bin/env python3
"""Writes releases.json for a release folder (docs/release.md).

Usage: python3 scripts/release-manifest.py [dist]   (default: target/release/dist)

Reads the assets in the folder, computes size and SHA-256, checks each installer's signature and
writes <dist>/releases.json. The landing page reads it to offer the installer for the visitor's
system. URLs point at the GitHub release asset of the version tag; GITOODO_RELEASE_BASE overrides
the base (e.g. a fork: https://github.com/<owner>/<repo>/releases/download).
Standard library only; the signature checks need macOS (codesign, stapler).
"""

from __future__ import annotations

import datetime
import hashlib
import json
import os
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASE = os.environ.get(
    "GITOODO_RELEASE_BASE", "https://github.com/silvio-l/gitoodo/releases/download"
).rstrip("/")
SCHEMA_VERSION = 1


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def checked_sha(path: Path) -> str:
    """SHA-256 of an asset; a .sha256 file beside it must match."""
    got = sha256(path)
    side = path.with_name(path.name + ".sha256")
    if side.exists() and side.read_text().split()[0] != got:
        sys.exit(f"error: {side.name} does not match {path.name}")
    return got


def ok(*cmd: str) -> bool:
    return subprocess.run(cmd, capture_output=True).returncode == 0


def authenticode_signed(path: Path) -> bool:
    """True when the PE file carries an Authenticode certificate table (not whether it verifies)."""
    data = path.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    magic = struct.unpack_from("<H", data, pe + 24)[0]
    dirs = pe + 24 + (96 if magic == 0x10B else 112)
    _, size = struct.unpack_from("<II", data, dirs + 4 * 8)
    return size > 0


def msix_signed(path: Path) -> bool:
    """True when the MSIX carries a package signature (AppxSignature.p7x; not whether it verifies)."""
    try:
        with zipfile.ZipFile(path) as z:
            return "AppxSignature.p7x" in z.namelist()
    except zipfile.BadZipFile:
        return False


def check_appinstaller(path: Path, version: str, msix: str) -> None:
    """The App Installer file must name this release's MSIX, or updates would go astray."""
    import xml.etree.ElementTree as ET

    ns = "{http://schemas.microsoft.com/appx/appinstaller/2018}"
    main = ET.parse(path).getroot().find(f"{ns}MainPackage")
    if main is None or main.get("Version") != f"{version}.0" or not main.get("Uri", "").endswith(f"/{msix}"):
        sys.exit(f"error: {path.name} does not name {msix} ({version}.0)")


def mac_minimum() -> str:
    conf = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text())
    # Tauri's default when the config sets none.
    return conf.get("bundle", {}).get("macOS", {}).get("minimumSystemVersion") or "10.13"


def main() -> None:
    dist = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/dist")
    version = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text())["version"]
    tag = f"v{version}"

    def entry(path: Path) -> dict:
        return {
            "file": path.name,
            "url": f"{BASE}/{tag}/{path.name}",
            "size": path.stat().st_size,
            "sha256": checked_sha(path),
        }

    downloads: dict[str, dict] = {}
    dmg = dist / f"Gitoodo-{version}-macos-arm64.dmg"
    if dmg.exists():
        mac_ok = ok("codesign", "--verify", "--strict", str(dmg))
        downloads["mac"] = {
            **entry(dmg),
            "kind": "dmg",
            "arch": "arm64",
            "minOs": mac_minimum(),
            "signed": mac_ok,
            "notarized": mac_ok and ok("xcrun", "stapler", "validate", str(dmg)),
        }
    exe = dist / f"Gitoodo-{version}-windows-x64-setup.exe"
    msix = dist / f"Gitoodo-{version}-windows-x64.msix"
    appinstaller = dist / "Gitoodo.appinstaller"
    if exe.exists():
        downloads["windowsSetup"] = {
            **entry(exe),
            "kind": "nsis",
            "arch": "x64",
            "minOs": "10",
            "signed": authenticode_signed(exe),
            "notarized": False,
        }
    if msix.exists():
        downloads["windowsMsix"] = {
            **entry(msix),
            "kind": "msix",
            "arch": "x64",
            # AppxManifest.direct.template.xml: Windows 10 2004 (build 19041) or later.
            "minOs": "10.0.19041",
            "signed": msix_signed(msix),
            "notarized": False,
        }
        if appinstaller.exists():
            check_appinstaller(appinstaller, version, msix.name)
            downloads["windowsMsix"]["appInstaller"] = {
                "file": appinstaller.name,
                "url": f"{BASE.rsplit('/download', 1)[0]}/latest/download/{appinstaller.name}",
            }
    # The Windows download the page and install.ps1 offer first: the MSIX once it is signed (an
    # unsigned one installs only in developer tests), otherwise the setup.
    msix_entry = downloads.get("windowsMsix")
    if msix_entry and (msix_entry["signed"] or "windowsSetup" not in downloads):
        downloads["windows"] = msix_entry
    elif "windowsSetup" in downloads:
        downloads["windows"] = downloads["windowsSetup"]
    if not downloads:
        sys.exit(f"error: no installer for {version} in {dist}")

    # Every file of the release except the checksum files and this manifest.
    assets = [
        entry(p)
        for p in sorted(dist.iterdir())
        if p.is_file()
        and p.name != "releases.json"
        and not p.name.startswith(".")
        and not p.name.endswith(".sha256")
    ]
    # The one-line installers read these assets (install.sh the zip, install.ps1 the manifest).
    for script in ("install.sh", "uninstall.sh", "install.ps1", "uninstall.ps1"):
        if not (dist / script).exists():
            sys.exit(f"error: {script} is missing; copy it from scripts/")
    for name in (dmg.name, exe.name, msix.name, appinstaller.name, "Gitoodo-macos-arm64.zip"):
        if (dist / name).exists() and not (dist / f"{name}.sha256").exists():
            sys.exit(f"error: {name}.sha256 is missing")
    manifest = {
        "schemaVersion": SCHEMA_VERSION,
        "version": version,
        "tag": tag,
        "date": datetime.date.today().isoformat(),
        "releaseUrl": f"{BASE.rsplit('/download', 1)[0]}/tag/{tag}",
        "downloads": downloads,
        "macInstallCommand": "curl -fsSL https://gitoodo.com/install.sh | bash",
        "macUninstallCommand": "curl -fsSL https://gitoodo.com/uninstall.sh | bash",
        "windowsInstallCommand": "irm https://gitoodo.com/install.ps1 | iex",
        "windowsUninstallCommand": "irm https://gitoodo.com/uninstall.ps1 | iex",
        "assets": assets,
    }
    (dist / "releases.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"wrote {dist / 'releases.json'}: " + ", ".join(sorted(downloads)))


if __name__ == "__main__":
    main()
