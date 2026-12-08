#!/usr/bin/env bash
# Test of package-managers.py: a made-up releases.json gives a cask with the release's version and
# checksum and three winget manifests for the NSIS setup; a Mac download that is not notarized, a
# missing Windows setup and a cask URL that differs from the release are refused. Temp folder only.
# With brew installed, `brew style` checks the written cask too.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/package-managers.py"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fails=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fails=$((fails + 1)); fi; }

write() { # write <file> <mac-notarized> <with-setup> <mac-url-version>
  python3 - "$@" <<'EOF'
import json, sys
path, notarized, with_setup, url_version = sys.argv[1], sys.argv[2] == "1", sys.argv[3] == "1", sys.argv[4]
base = "https://github.com/silvio-l/gitoodo/releases/download/v"
downloads = {"mac": {"file": "Gitoodo-9.8.7-macos-arm64.dmg",
                     "url": f"{base}{url_version}/Gitoodo-{url_version}-macos-arm64.dmg",
                     "sha256": "a" * 64, "kind": "dmg", "signed": True, "notarized": notarized}}
if with_setup:
    downloads["windowsSetup"] = {"file": "Gitoodo-9.8.7-windows-x64-setup.exe",
                                 "url": f"{base}9.8.7/Gitoodo-9.8.7-windows-x64-setup.exe",
                                 "sha256": "b" * 64, "kind": "nsis", "signed": False}
json.dump({"version": "9.8.7", "downloads": downloads}, open(path, "w"))
EOF
}

write "$tmp/ok.json" 1 1 9.8.7
python3 "$script" "$tmp/ok.json" "$tmp/out" >/dev/null
cask="$tmp/out/homebrew/Casks/gitoodo.rb"
wg="$tmp/out/winget/manifests/g/Gitoodo/Gitoodo/9.8.7"
check "cask carries the version" "grep -q '^  version \"9.8.7\"$' '$cask'"
check "cask carries the checksum" "grep -q '^  sha256 \"$(printf 'a%.0s' {1..64})\"$' '$cask'"
check "cask drops the template's unpublished note" "! grep -q 'Not published yet' '$cask'"
check "winget: three manifests" "[ \"\$(ls '$wg' | wc -l | tr -d ' ')\" = 3 ]"
check "winget: NSIS setup, per user" "grep -q '^InstallerType: nullsoft$' '$wg/Gitoodo.Gitoodo.installer.yaml' && grep -q '^Scope: user$' '$wg/Gitoodo.Gitoodo.installer.yaml'"
check "winget: upper-case checksum" "grep -q '^  InstallerSha256: $(printf 'B%.0s' {1..64})$' '$wg/Gitoodo.Gitoodo.installer.yaml'"
check "winget: no identifier from a person's name" "grep -q '^PackageIdentifier: Gitoodo.Gitoodo$' '$wg/Gitoodo.Gitoodo.yaml'"

write "$tmp/unnotarized.json" 0 1 9.8.7
check "refuses a Mac download that is not notarized" "! python3 '$script' '$tmp/unnotarized.json' '$tmp/x' >/dev/null 2>&1"
write "$tmp/nosetup.json" 1 0 9.8.7
check "refuses a release without the Windows setup" "! python3 '$script' '$tmp/nosetup.json' '$tmp/x' >/dev/null 2>&1"
write "$tmp/otherurl.json" 1 1 1.0.0
check "refuses a Mac URL that differs from the cask's" "! python3 '$script' '$tmp/otherurl.json' '$tmp/x' >/dev/null 2>&1"

if command -v brew >/dev/null 2>&1; then
  check "brew style passes on the cask" "HOMEBREW_NO_AUTO_UPDATE=1 brew style '$cask' >/dev/null 2>&1"
else
  echo "skip brew style (brew missing)"
fi

[ "$fails" = 0 ] || { echo "package-managers.test: $fails failed"; exit 1; }
echo "package-managers.test: ok"
