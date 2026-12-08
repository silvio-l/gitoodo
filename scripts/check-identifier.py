#!/usr/bin/env python3
"""Gate for the app identifier (#595): one identifier everywhere, no personal one.

1. Forbidden: identifiers built from a person's name (`online.lindstedt…`, `….lindstedt.…`,
   `HKCU\\Software\\lindstedt`). The former identifier of Gitoodo 0.1.x may appear only where
   ALLOWED says, and only in the forms listed there; anything else, e.g. a new
   `online.lindstedt.gitoodo.<thing>`, fails.
2. Consistency: the identifier lives in crates/core/src/paths.rs (`app_identifier!`); every file
   that cannot derive it is compared with it here (src-tauri/src/identity_files.rs checks the
   Tauri configs, Info.plist and entitlements once more from Rust).

Run from the repository root: python3 -I scripts/check-identifier.py [--self-test]
"""

import json
import re
import subprocess
import sys
from pathlib import Path

# Identifier-like uses of the name: reverse-DNS parts, the old domain, the NSIS publisher key.
FORBIDDEN = re.compile(
    r"online\.lindstedt|lindstedt\.(?:online|gitoodo|app)\b|[a-z0-9-]\.lindstedt\.[a-z]"
    r"|Software\\+lindstedt",
    re.IGNORECASE,
)
# The whole token around a match (an identifier with its dotted suffixes or a path segment).
TOKEN_CHARS = re.compile(r"[A-Za-z0-9._\\-]")

LEGACY = r"online\.lindstedt\.gitoodo"
# path or directory prefix -> (allowed tokens as a full-match regex, why).
ALLOWED = {
    "crates/core/src/identity_migration.rs": (
        LEGACY,
        "the one-time move reads the former identifier's folders, labels and keychain group",
    ),
    "src-tauri/Entitlements.direct.keychain.plist": (
        r"Q7V3X27S2U\." + LEGACY,
        "second keychain group, only so the move can take the tokens from it",
    ),
    "scripts/install.sh": (LEGACY, "quits a running 0.1.x app, keeps its folder for the move"),
    "scripts/install.ps1": (LEGACY, "replaces the 0.1.x MSIX package"),
    "scripts/uninstall.sh": (LEGACY, "removes what 0.1.x left"),
    "scripts/uninstall.ps1": (LEGACY, "removes what 0.1.x left"),
    "scripts/uninstall-keep-repos.test.sh": (LEGACY, "tests reading 0.1.x settings"),
    "scripts/uninstall-windows.test.ps1": (LEGACY, "tests reading 0.1.x settings"),
    "packaging/homebrew/gitoodo.rb": (
        LEGACY + r"(?:\.(?:daemon|dispatcher|plist|savedState|binarycookies))?",
        "uninstall/zap of what 0.1.x left",
    ),
    "CHANGELOG.md": (LEGACY, "the migration note"),
    "docs/release.md": (LEGACY, "the migration section"),
    "docs/permissions.md": (LEGACY, "explains the former keychain group in the entitlements"),
    "docs/ui-audit/": (
        LEGACY + r"(?:\.(?:audit|testaccess))?",
        "historical evidence of runs before the change",
    ),
    "scripts/check-identifier.py": (r".*", "this gate"),
}


def allowed(path: str, token: str) -> bool:
    for prefix, (pattern, _why) in ALLOWED.items():
        if (path == prefix or (prefix.endswith("/") and path.startswith(prefix))) and re.fullmatch(
            pattern, token
        ):
            return True
    return False


def token_at(line: str, start: int, end: int) -> str:
    match_start = start
    while start > 0 and TOKEN_CHARS.match(line[start - 1]):
        start -= 1
    while end < len(line) and TOKEN_CHARS.match(line[end]):
        end += 1
    token = line[start:end]
    if "\\" in token and "software" not in token.lower():
        # A Windows path: only the segment that holds the match.
        offset = match_start - start
        for segment in re.finditer(r"[^\\]+", token):
            if segment.start() <= offset < segment.end():
                token = segment.group()
                break
    return token.strip(".\\")


def scan(path: str, text: str) -> list[str]:
    problems = []
    for number, line in enumerate(text.splitlines(), 1):
        for match in FORBIDDEN.finditer(line):
            token = token_at(line, match.start(), match.end())
            if not allowed(path, token):
                problems.append(f"{path}:{number}: '{token}' (identifier: see CLAUDE.md, #595)")
    return problems


def tracked_files() -> list[str]:
    out = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        check=True,
        capture_output=True,
    ).stdout
    return [p for p in out.decode().split("\0") if p and Path(p).is_file()]


def read_text(path: str) -> str | None:
    data = Path(path).read_bytes()
    if b"\0" in data[:8192]:
        return None
    return data.decode("utf-8", errors="replace")


def first(pattern: str, path: str) -> str:
    match = re.search(pattern, Path(path).read_text(encoding="utf-8"), re.MULTILINE)
    if not match:
        raise SystemExit(f"check-identifier: no match for {pattern!r} in {path}")
    return match.group(1)


def consistency() -> list[str]:
    rust = "crates/core/src/paths.rs"
    ident = first(r'macro_rules! app_identifier \{\s*\(\) => \{\s*"([^"]+)"', rust)
    team = first(r'macro_rules! apple_team_id \{\s*\(\) => \{\s*"([^"]+)"', rust)
    legacy = first(r'macro_rules! legacy_identifier \{\s*\(\) => \{\s*"([^"]+)"', "crates/core/src/identity_migration.rs")
    conf = lambda p: json.loads(Path(p).read_text(encoding="utf-8"))  # noqa: E731
    expect = {
        ("src-tauri/tauri.conf.json", "identifier"): (conf("src-tauri/tauri.conf.json")["identifier"], ident),
        ("src-tauri/tauri.test-access.conf.json", "identifier"): (
            conf("src-tauri/tauri.test-access.conf.json")["identifier"],
            f"{ident}.testaccess",
        ),
        ("src-tauri/macos/GitoodoService.Info.plist", "CFBundleIdentifier"): (
            first(r"<key>CFBundleIdentifier</key>\s*<string>([^<]+)", "src-tauri/macos/GitoodoService.Info.plist"),
            f"{ident}.service",
        ),
        ("scripts/install.sh", "identifier"): (first(r'^identifier="([^"]+)"', "scripts/install.sh"), ident),
        ("scripts/uninstall.sh", "identifier"): (first(r'^identifier="([^"]+)"', "scripts/uninstall.sh"), ident),
        ("scripts/install.ps1", "$GitoodoIdentifier"): (
            first(r"^\$GitoodoIdentifier = '([^']+)'", "scripts/install.ps1"),
            ident,
        ),
        ("scripts/uninstall.ps1", "$GitoodoIdentifier"): (
            first(r"^\$GitoodoIdentifier = '([^']+)'", "scripts/uninstall.ps1"),
            ident,
        ),
        ("fastlane/Appfile", "app_identifier"): (
            first(r'^app_identifier\(ENV\["GITOODO_APP_ID"\] \|\| "([^"]+)"\)', "fastlane/Appfile"),
            ident,
        ),
        ("scripts/install.sh", "team_id"): (first(r'^team_id="([^"]+)"', "scripts/install.sh"), team),
    }
    # The native phone app (src-mobile, #1893): its own App ID below the desktop's, in the Tauri
    # config and in the iOS and Android projects `tauri ios init` / `tauri android init` wrote.
    phone = f"{ident}.mobile"
    apple = "src-mobile/gen/apple/project.yml"
    gradle = "src-mobile/gen/android/app/build.gradle.kts"
    expect.update(
        {
            ("src-mobile/tauri.conf.json", "identifier"): (conf("src-mobile/tauri.conf.json")["identifier"], phone),
            (apple, "bundleIdPrefix"): (first(r"^\s*bundleIdPrefix: (\S+)", apple), phone),
            (apple, "PRODUCT_BUNDLE_IDENTIFIER"): (first(r"^\s*PRODUCT_BUNDLE_IDENTIFIER: (\S+)", apple), phone),
            (gradle, "namespace"): (first(r'^\s*namespace = "([^"]+)"', gradle), phone),
            (gradle, "applicationId"): (first(r'^\s*applicationId = "([^"]+)"', gradle), phone),
        }
    )
    pbxproj = "src-mobile/gen/apple/gitoodo-mobile.xcodeproj/project.pbxproj"
    ids = set(re.findall(r"PRODUCT_BUNDLE_IDENTIFIER = ([^;]+);", Path(pbxproj).read_text(encoding="utf-8")))
    # The app and its notification extension (`gitoodo-push`, #1898).
    expect[(pbxproj, "PRODUCT_BUNDLE_IDENTIFIER")] = (
        ", ".join(sorted(ids)) or "(none)",
        f"{phone}, {phone}.push",
    )
    for path, pattern in [
        ("scripts/install.sh", r'^legacy_identifier="([^"]+)"'),
        ("scripts/uninstall.sh", r'^legacy_identifier="([^"]+)"'),
        ("scripts/install.ps1", r"^\$GitoodoLegacyIdentifier = '([^']+)'"),
        ("scripts/uninstall.ps1", r"^\$GitoodoLegacyIdentifier = '([^']+)'"),
    ]:
        expect[(path, "legacy identifier")] = (first(pattern, path), legacy)
    problems = [
        f"{path}: {what} is '{got}', expected '{want}' (from {rust})"
        for (path, what), (got, want) in expect.items()
        if got != want
    ]
    # Entitlements: the claimed App ID and the shared keychain group, first.
    group = f"{team}.{ident}"
    for path, app_id in [
        ("src-tauri/Entitlements.direct.keychain.plist", f"{team}.{ident}"),
        ("src-tauri/Entitlements.appstore.keychain.plist", f"{team}.{ident}"),
        ("src-tauri/Entitlements.service.plist", f"{team}.{ident}.service"),
    ]:
        got_id = first(r"<key>com\.apple\.application-identifier</key>\s*<string>([^<]+)", path)
        got_group = first(r"<key>keychain-access-groups</key>\s*<array>\s*<string>([^<]+)", path)
        if got_id != app_id:
            problems.append(f"{path}: application-identifier '{got_id}', expected '{app_id}'")
        if got_group != group:
            problems.append(f"{path}: first keychain group '{got_group}', expected '{group}'")
    # The login items: file name, label and the paths the sidecar overlay bundles.
    agents = Path("src-tauri/macos/LaunchAgents")
    sidecar = Path("src-tauri/tauri.sidecar.conf.json").read_text(encoding="utf-8")
    for service in ("daemon", "dispatcher"):
        name = f"{ident}.{service}.plist"
        plist = agents / name
        if not plist.is_file():
            problems.append(f"{plist}: missing (login item of {service})")
            continue
        label = first(r"<key>Label</key>\s*<string>([^<]+)", str(plist))
        if label != f"{ident}.{service}":
            problems.append(f"{plist}: Label '{label}', expected '{ident}.{service}'")
        if f"macos/LaunchAgents/{name}" not in sidecar:
            problems.append(f"src-tauri/tauri.sidecar.conf.json: does not bundle {name}")
    for plist in agents.glob("*.plist"):
        if not plist.name.startswith(f"{ident}."):
            problems.append(f"{plist}: login item of another identifier")
    cask = Path("packaging/homebrew/gitoodo.rb").read_text(encoding="utf-8")
    for needed in (f'"{ident}"', f'"{ident}.daemon"', f'"~/Library/Application Support/{ident}"'):
        if needed not in cask:
            problems.append(f"packaging/homebrew/gitoodo.rb: missing {needed}")
    return problems


def self_test() -> None:
    # Internal audit notes; written in two parts so the public export does not take it for a link.
    AUDIT = "docs/ui-audit" + "/"
    lcu = "online.lindstedt.gitoodo" + ".lcu-agent"
    cases = [
        ("scripts/uninstall.sh", f'labels+=("{lcu}")', False),
        ("skill/x.md", f"`{lcu}`", False),
        (AUDIT + "x.md", f"label {lcu}", False),
        ("docs/daemon.md", "~/Library/Logs/online.lindstedt.gitoodo/", False),
        ("scripts/install.ps1", "'HKCU:\\Software\\lindstedt\\Gitoodo'", False),
        ("scripts/uninstall.ps1", "%LOCALAPPDATA%\\online.lindstedt.gitoodo\\logs", True),
        ("scripts/uninstall.ps1", "%LOCALAPPDATA%\\online.lindstedt.gitoodo.lcu-agent\\x", False),
        ("src/x.ts", "com.lindstedt.gitoodo", False),
        ("scripts/uninstall.sh", 'legacy_identifier="online.lindstedt.gitoodo"', True),
        ("packaging/homebrew/gitoodo.rb", '"online.lindstedt.gitoodo.daemon",', True),
        (AUDIT + "r.md", "identifier `online.lindstedt.gitoodo.testaccess`", True),
        ("site/src/docs.test.ts", r"/lindstedt\.online/", True),
        ("LICENSE", "Copyright Silvio Lindstedt", True),
        ("README.md", "https://buymeacoffee.com/silviolindstedt", True),
    ]
    for path, line, ok in cases:
        if (not scan(path, line)) != ok:
            raise SystemExit(f"check-identifier self-test: {path}: {line!r} should {'pass' if ok else 'fail'}")


def main() -> int:
    self_test()
    if "--self-test" in sys.argv[1:]:
        print("check-identifier: self-test passed")
        return 0
    problems = []
    for path in tracked_files():
        text = read_text(path)
        if text is not None:
            problems += scan(path, text)
    problems += consistency()
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        print(
            f"check-identifier: {len(problems)} problem(s); the identifier comes from "
            "crates/core/src/paths.rs, see CLAUDE.md",
            file=sys.stderr,
        )
        return 1
    print("check-identifier: one identifier everywhere")
    return 0


if __name__ == "__main__":
    sys.exit(main())
