# Test of install.ps1's checks (#564), without Pester and without installing anything: the
# manifest entry, the checksum, the publisher decision and the user PATH update (on a scratch
# registry key, Windows only). Loads the script's functions through GITOODO_INSTALL_LIBRARY.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/install-windows.test.ps1
# The end-to-end run (download, setup, update, uninstall) is described in docs/release.md.
$ErrorActionPreference = 'Stop'
$env:GITOODO_INSTALL_LIBRARY = '1'
$env:GITOODO_TEST_NO_BROADCAST = '1'
try { . (Join-Path $PSScriptRoot 'install.ps1') } finally { Remove-Item Env:\GITOODO_INSTALL_LIBRARY }

$fails = 0
function Check([string]$What, [scriptblock]$Test) {
    $ok = $false
    try { $ok = [bool](& $Test) } catch { $ok = $false }
    if ($ok) { Write-Output "ok    $What" } else { Write-Output "FAIL  $What"; $script:fails++ }
}
function Throws([scriptblock]$Block) { try { & $Block; $false } catch { $true } }

$sha = 'ab' * 32
function Manifest($File, $Sha) { [pscustomobject]@{ version = '1.2.3'; downloads = [pscustomobject]@{ windows = [pscustomobject]@{ file = $File; sha256 = $Sha } } } }

# Manifest entry
$e = Get-ManifestEntry (Manifest 'Gitoodo-1.2.3-windows-x64-setup.exe' $sha.ToUpper())
Check 'manifest: file, lower-case checksum and version' { $e.File -eq 'Gitoodo-1.2.3-windows-x64-setup.exe' -and $e.Sha256 -eq $sha -and $e.Version -eq '1.2.3' }
Check 'manifest: a path instead of a file name is refused' { Throws { Get-ManifestEntry (Manifest '..\evil\Gitoodo-1-windows-x64-setup.exe' $sha) } }
Check 'manifest: another file type is refused' { Throws { Get-ManifestEntry (Manifest 'Gitoodo-1.2.3-windows-x64-setup.msi' $sha) } }
Check 'manifest: an MSIX path is refused' { Throws { Get-ManifestEntry (Manifest '..\Gitoodo-1.2.3-windows-x64.msix' $sha) } }
Check 'manifest: a short checksum is refused' { Throws { Get-ManifestEntry (Manifest 'Gitoodo-1.2.3-windows-x64-setup.exe' 'abc') } }
Check 'manifest: no Windows entry is refused' { Throws { Get-ManifestEntry ([pscustomobject]@{ downloads = [pscustomobject]@{} }) } }
Check 'manifest: a setup entry is of kind setup' { $e.Kind -eq 'setup' -and $e.AppInstaller -eq '' }

# MSIX and setup side by side (release-manifest.py: `windows` is the one offered first)
$msixE = [pscustomobject]@{ file = 'Gitoodo-1.2.3-windows-x64.msix'; sha256 = $sha; kind = 'msix'; appInstaller = [pscustomobject]@{ url = 'https://github.com/silvio-l/gitoodo/releases/latest/download/Gitoodo.appinstaller' } }
$setupE = [pscustomobject]@{ file = 'Gitoodo-1.2.3-windows-x64-setup.exe'; sha256 = $sha; kind = 'nsis' }
$both = [pscustomobject]@{ version = '1.2.3'; downloads = [pscustomobject]@{ windows = $msixE; windowsMsix = $msixE; windowsSetup = $setupE } }
Check 'manifest: auto takes the first offered (MSIX)' { (Get-ManifestEntry $both).Kind -eq 'msix' }
Check 'manifest: the MSIX carries its App Installer link' { (Get-ManifestEntry $both 'msix').AppInstaller -like 'https://*/Gitoodo.appinstaller' }
Check 'manifest: -Package setup takes the setup' { (Get-ManifestEntry $both 'setup').File -eq 'Gitoodo-1.2.3-windows-x64-setup.exe' }
$setupOnly = [pscustomobject]@{ version = '1.2.3'; downloads = [pscustomobject]@{ windows = $setupE; windowsSetup = $setupE } }
Check 'manifest: -Package msix without an MSIX is refused' { Throws { Get-ManifestEntry $setupOnly 'msix' } }
$badAi = [pscustomobject]@{ file = 'Gitoodo-1.2.3-windows-x64.msix'; sha256 = $sha; appInstaller = [pscustomobject]@{ url = 'http://evil.test/x.appinstaller' } }
Check 'manifest: a foreign App Installer link is refused' { Throws { Get-ManifestEntry ([pscustomobject]@{ version = '1'; downloads = [pscustomobject]@{ windows = $badAi } }) } }
$wrongKind = [pscustomobject]@{ version = '1'; downloads = [pscustomobject]@{ windowsMsix = $setupE } }
Check 'manifest: a setup file under windowsMsix is refused' { Throws { Get-ManifestEntry $wrongKind 'msix' } }
Check 'kind: msix and setup names' { (Get-InstallerKind 'Gitoodo-1.2.3-windows-x64.msix') -eq 'msix' -and (Get-InstallerKind 'Gitoodo-1.2.3-windows-x64-setup.exe') -eq 'setup' -and $null -eq (Get-InstallerKind 'Gitoodo.appinstaller') }
Check 'subject: CN is read from an MSIX publisher' { (Get-SubjectCn 'CN=Silvio Lindstedt, O=Silvio Lindstedt, C=DE') -eq 'Silvio Lindstedt' }
Check 'subject: quoted CN' { (Get-SubjectCn 'O=x, CN="Lindstedt, Silvio"') -eq 'Lindstedt, Silvio' }
Check 'release URL: https accepted' { Test-ReleaseBase 'https://github.com/silvio-l/gitoodo/releases/latest/download' }
Check 'release URL: http from this machine accepted' { (Test-ReleaseBase 'http://127.0.0.1:8765') -and (Test-ReleaseBase 'http://localhost:8765') }
Check 'release URL: http from another host refused' { -not (Test-ReleaseBase 'http://evil.test/download') }
Check 'release URL: other schemes and relative refused' { -not (Test-ReleaseBase 'ftp://evil.test/x') -and -not (Test-ReleaseBase 'file:///C:/x') -and -not (Test-ReleaseBase 'downloads') }

# Checksum
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("gitoodo-install-test-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $f = Join-Path $tmp 'x.bin'
    [IO.File]::WriteAllText($f, 'gitoodo')
    Check 'sha256 matches the known value' { (Get-FileSha256 $f) -eq '559c3aa47c9430134d546e33fc411de2579526598c529354cda07a9c2159f8df' }
} finally { Remove-Item -Recurse -Force -LiteralPath $tmp }

# Publisher
Check 'signed by the expected publisher: accepted' { $null -eq (Get-SignatureProblem 'Valid' 'Silvio Lindstedt' 'AA' 'Silvio Lindstedt' '' $false) }
Check 'publisher name is compared without case' { $null -eq (Get-SignatureProblem 'Valid' 'silvio lindstedt' 'AA' 'Silvio Lindstedt' '' $false) }
Check 'signed by someone else: refused' { (Get-SignatureProblem 'Valid' 'Mallory' 'AA' 'Silvio Lindstedt' '' $false) -match "signed by 'Mallory'" }
Check 'signed by someone else: refused even with -AllowUnsigned' { $null -ne (Get-SignatureProblem 'Valid' 'Mallory' 'AA' 'Silvio Lindstedt' '' $true) }
Check 'pinned thumbprint: accepted' { $null -eq (Get-SignatureProblem 'Valid' 'Other CN' 'AB CD' 'Silvio Lindstedt' 'abcd' $false) }
Check 'unsigned: refused by default, with both ways on' { $p = Get-SignatureProblem 'NotSigned' '' '' 'Silvio Lindstedt' '' $false; ($p -match 'GITOODO_ALLOW_UNSIGNED') -and ($p -match 'Run anyway') -and ($p -match '#download') }
Check 'pinned thumbprint among several: accepted' { $null -eq (Get-SignatureProblem 'Valid' 'Other CN' 'AB CD' 'Silvio Lindstedt' @('', 'ffff', 'abcd') $false) }
Check 'pinned issuer: same name from another CA refused' { (Get-SignatureProblem 'Valid' 'Silvio Lindstedt' 'AA' 'Silvio Lindstedt' '' $false 'Rogue CA' 'Trusted CA') -match "issued by 'Rogue CA'" }
Check 'pinned issuer: same name from that CA accepted' { $null -eq (Get-SignatureProblem 'Valid' 'Silvio Lindstedt' 'AA' 'Silvio Lindstedt' '' $false 'trusted ca' 'Trusted CA') }
Check 'pinned issuers: any of several CAs accepted' { $null -eq (Get-SignatureProblem 'Valid' 'Silvio Lindstedt' 'AA' 'Silvio Lindstedt' '' $false 'CA 02' @('', 'CA 01', 'ca 02')) }
Check 'pinned issuers: a CA outside the list refused' { (Get-SignatureProblem 'Valid' 'Silvio Lindstedt' 'AA' 'Silvio Lindstedt' '' $false 'CA 03' @('CA 01', 'CA 02')) -match "not by 'CA 01' or 'CA 02'" }
Check 'pin constants stay empty until the certificate exists' { $GitoodoSignerThumbprint -eq '' -and @($GitoodoSignerIssuers).Count -eq 0 }
Check 'unsigned: accepted with -AllowUnsigned' { $null -eq (Get-SignatureProblem 'NotSigned' '' '' 'Silvio Lindstedt' '' $true) }
foreach ($status in 'HashMismatch', 'NotTrusted', 'UnknownError') {
    Check "broken signature ($status): refused even with -AllowUnsigned" { $null -ne (Get-SignatureProblem $status 'Silvio Lindstedt' 'AA' 'Silvio Lindstedt' '' $true) }
}

# User PATH on a scratch key (keeps REG_EXPAND_SZ entries unexpanded, adds once)
if ([Environment]::OSVersion.Platform -eq 'Win32NT') {
    $key = 'HKCU:\Software\GitoodoInstallTest\Environment'
    New-Item -Path $key -Force | Out-Null
    try {
        Set-ItemProperty -LiteralPath $key -Name Path -Value '%USERPROFILE%\tools;C:\x' -Type ExpandString
        Check 'path: added' { Add-UserPathEntry 'C:\Gitoodo\bin' $key }
        Check 'path: second add is a no-op' { -not (Add-UserPathEntry 'C:\Gitoodo\bin\' $key) }
        $raw = (Get-Item -LiteralPath $key).GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        Check 'path: other entries stay unexpanded' { $raw -eq '%USERPROFILE%\tools;C:\x;C:\Gitoodo\bin' }
        Check 'path: value stays REG_EXPAND_SZ' { (Get-Item -LiteralPath $key).GetValueKind('Path') -eq 'ExpandString' }
    } finally { Remove-Item -Recurse -Force 'HKCU:\Software\GitoodoInstallTest' }
} else { Write-Output 'skip  path checks (Windows only)' }

if ($fails -ne 0) { Write-Output "$fails check(s) failed"; exit 1 }
Write-Output 'install.ps1 checks: all passed'
exit 0
