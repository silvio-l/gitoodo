# Installs or updates Gitoodo on Windows 10/11 (x64) in one step (#564), without admin rights:
#   irm https://gitoodo.com/install.ps1 | iex
# Reads releases.json of the release, downloads the installer it names, checks the SHA-256 from
# the manifest and the publisher's signature, installs it for you and opens the app:
#   - the MSIX (once the release has a signed one): Windows installs it per user and puts the
#     `gitoodo` command on the PATH itself; updates come through the release's App Installer file;
#   - otherwise the per-user setup: runs silently (installs to %LOCALAPPDATA%\Gitoodo) and puts
#     the `gitoodo` command on your user PATH.
# Running it again updates in place; settings, accounts, tokens and the background service stay.
# Switching between MSIX and setup (-Package) removes the other one first and keeps all of that.
#
# Options (with `irm | iex` set them as environment variables, or run
#   & ([scriptblock]::Create((irm https://gitoodo.com/install.ps1))) -NoOpen ):
#   -ReleaseUrl  GITOODO_RELEASE_URL  base URL that holds releases.json and the installers (https;
#                                     plain http only from this machine, for a local test release)
#                                     (default: the latest GitHub release)
#   -Package     GITOODO_PACKAGE      auto (default: what the release offers first), msix or setup
#   -Setup       GITOODO_SETUP        a local setup .exe or .msix instead of a download;
#                                     releases.json or <file>.sha256 must lie beside it
#   -Signer      GITOODO_SIGNER       expected publisher (certificate CN), default below
#   -Thumbprint  GITOODO_SIGNER_THUMBPRINT  accept this certificate thumbprint as well
#   -AllowUnsigned  GITOODO_ALLOW_UNSIGNED=1  accept a setup without any signature (releases
#                                     before the Windows certificate, development builds); the
#                                     checksum still counts, a wrong or broken signature is
#                                     always refused
#   -NoOpen      GITOODO_NO_OPEN=1    do not open the app afterwards
#   -NoPath      GITOODO_NO_PATH=1    setup: do not add the command to the user PATH
#   -NoAutoUpdate GITOODO_NO_AUTO_UPDATE=1  MSIX: do not let Windows update it from the release
[CmdletBinding()]
param(
    [string]$ReleaseUrl = $env:GITOODO_RELEASE_URL,
    [ValidateSet('', 'auto', 'msix', 'setup')][string]$Package = $env:GITOODO_PACKAGE,
    [string]$Setup = $env:GITOODO_SETUP,
    [string]$Signer = $env:GITOODO_SIGNER,
    [string]$Thumbprint = $env:GITOODO_SIGNER_THUMBPRINT,
    [switch]$AllowUnsigned,
    [switch]$NoOpen,
    [switch]$NoPath,
    [switch]$NoAutoUpdate
)

# The publisher of the signed release: the CN of the Authenticode certificate. Placeholder until
# the Windows signing certificate exists (docs/release.md, "Windows publisher check"); check it
# against the first signed setup (Get-AuthenticodeSignature <setup>).SignerCertificate.Subject
# and pin it here.
$GitoodoSigner = 'Silvio Lindstedt'
# TODO(signing): pin the certificate once it exists; both stay empty until then (no invented
# values). $GitoodoSignerThumbprint: the SHA-1 thumbprint of the release certificate, accepted
# without a name check (-Thumbprint adds one more); leave it empty for a signing service whose
# certificate changes with every signing day (Azure Artifact Signing). $GitoodoSignerIssuers: the
# CNs of the issuing CAs; when set, a matching publisher name alone is not enough, the issuer must
# be one of them (a signing service may issue from several intermediate CAs).
$GitoodoSignerThumbprint = ''
$GitoodoSignerIssuers = @()
$GitoodoReleaseUrl = 'https://github.com/silvio-l/gitoodo/releases/latest/download'
$GitoodoProduct = 'Gitoodo'
$GitoodoIdentifier = 'de.gitoodo.app'                 # crates/core/src/paths.rs (scripts/check-identifier.py)
$GitoodoUninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Gitoodo'
$GitoodoPackageName = $GitoodoIdentifier               # MSIX identity (src-tauri/windows/package.ps1)
# Gitoodo 0.1.x: folders and MSIX package of the former identifier (#595). An install replaces
# that package; the new app moves the folders, services and tokens on its first start.
$GitoodoLegacyIdentifier = 'online.lindstedt.gitoodo'
$GitoodoUninstallCommand = 'irm https://gitoodo.com/uninstall.ps1 | iex'

function Write-Gitoodo([string]$Text) { Write-Host "gitoodo: $Text" }

function Test-Truthy([string]$Value) { $Value -in @('1', 'true', 'yes') }

function Get-FileSha256([string]$Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($Path)
    try { return (-join ($sha.ComputeHash($stream) | ForEach-Object { $_.ToString('x2') })) }
    finally { $stream.Dispose(); $sha.Dispose() }
}

# Downloads only over https; plain http only from this machine (a locally served test release,
# docs/release.md), never from another host.
function Test-ReleaseBase([string]$Base) {
    try { $u = [Uri]$Base } catch { return $false }
    if (-not $u.IsAbsoluteUri) { return $false }
    if ($u.Scheme -eq 'https') { return $true }
    $u.Scheme -eq 'http' -and $u.IsLoopback
}

# The installer kind of a file name: 'msix', 'setup' or $null for anything else (a plain name
# of this release's pattern, never a path).
function Get-InstallerKind([string]$File) {
    if ($File -match '^Gitoodo-[0-9A-Za-z.+-]+-windows-x64-setup\.exe$') { return 'setup' }
    if ($File -match '^Gitoodo-[0-9A-Za-z.+-]+-windows-x64\.msix$') { return 'msix' }
    $null
}

# The Windows entry of releases.json for -Package (auto: `downloads.windows`, the one the release
# offers first; msix/setup: that kind): file name, checksum, kind and the App Installer link.
function Get-ManifestEntry($Manifest, [string]$Want = 'auto') {
    $d = $Manifest.downloads
    $entry = $null
    switch ($Want) {
        'msix' { $entry = $d.windowsMsix; if (-not $entry -and $d.windows.kind -eq 'msix') { $entry = $d.windows } }
        'setup' { $entry = $d.windowsSetup; if (-not $entry -and $d.windows.kind -ne 'msix') { $entry = $d.windows } }
        default { $entry = $d.windows }
    }
    if ($null -eq $entry) {
        if ($Want -in @('msix', 'setup')) { throw "the release has no Windows $Want" }
        throw 'the release has no Windows installer'
    }
    $file = [string]$entry.file
    $kind = Get-InstallerKind $file
    if (-not $kind) { throw "unexpected installer name in releases.json: '$file'" }
    if ($Want -in @('msix', 'setup') -and $kind -ne $Want) { throw "releases.json names $file for the $Want" }
    $sha = ([string]$entry.sha256).ToLowerInvariant()
    if ($sha -notmatch '^[0-9a-f]{64}$') { throw 'releases.json carries no valid SHA-256 for the installer' }
    $appInstaller = ''
    if ($kind -eq 'msix' -and $entry.appInstaller -and $entry.appInstaller.url) {
        $appInstaller = [string]$entry.appInstaller.url
        if ($appInstaller -notmatch '^https://[^\s]+/Gitoodo\.appinstaller$') { throw "unexpected App Installer link in releases.json: '$appInstaller'" }
    }
    [pscustomobject]@{ File = $file; Sha256 = $sha; Version = [string]$Manifest.version; Kind = $kind; AppInstaller = $appInstaller }
}

# What to do when the release's installer is not signed yet: the download with SmartScreen's
# two clicks, or this script with the explicit opt-in (the checksum is still checked).
$GitoodoUnsignedHelp = @'
the Windows installer of this release is not signed yet, so the one-line install stops here.
  Either download the setup from https://gitoodo.com/#download and run it;
  Windows SmartScreen warns once: choose "More info", then "Run anyway".
  Or accept the unsigned setup here (the SHA-256 from the release is still checked):
    $env:GITOODO_ALLOW_UNSIGNED = '1'; irm https://gitoodo.com/install.ps1 | iex
'@

# Decides whether a signature is acceptable. Returns $null when it is, else the reason.
#   Status       Valid, NotSigned, HashMismatch, NotTrusted, ...
#   SignerName   CN of the signing certificate; Thumbprint its thumbprint; Issuer the CA's CN
#   ExpectedThumbprints  thumbprints accepted without a name check (pinned and -Thumbprint)
#   ExpectedIssuers      when set, a matching name also needs one of these issuers
function Get-SignatureProblem([string]$Status, [string]$SignerName, [string]$SignerThumbprint,
    [string]$ExpectedSigner, [string[]]$ExpectedThumbprints, [bool]$AllowUnsigned,
    [string]$SignerIssuer = '', [string[]]$ExpectedIssuers = @()) {
    if ($Status -eq 'NotSigned') {
        if ($AllowUnsigned) { return $null }
        return $GitoodoUnsignedHelp
    }
    if ($Status -ne 'Valid') { return "the installer signature is not valid ($Status)" }
    if ($SignerThumbprint) {
        foreach ($t in @($ExpectedThumbprints | Where-Object { $_ })) {
            if ($SignerThumbprint.Replace(' ', '') -ieq $t.Replace(' ', '')) { return $null }
        }
    }
    if ($ExpectedSigner -and $SignerName -ieq $ExpectedSigner) {
        $issuers = @($ExpectedIssuers | Where-Object { $_ })
        if ($issuers.Count -eq 0) { return $null }
        foreach ($i in $issuers) { if ($SignerIssuer -ieq $i) { return $null } }
        return "the installer is signed by '$SignerName', but issued by '$SignerIssuer', not by '$($issuers -join "' or '")'"
    }
    return "the installer is signed by '$SignerName', not by '$ExpectedSigner'"
}

function Get-SignatureFacts([string]$Path) {
    $sig = Get-AuthenticodeSignature -LiteralPath $Path
    $name = ''; $print = ''; $issuer = ''
    if ($sig.SignerCertificate) {
        $name = $sig.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false)
        $issuer = $sig.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $true)
        $print = $sig.SignerCertificate.Thumbprint
    }
    [pscustomobject]@{ Status = [string]$sig.Status; Name = $name; Thumbprint = $print; Issuer = $issuer }
}

# --- The user PATH (HKCU\Environment), kept as REG_EXPAND_SZ ---------------------------------

function Get-UserPathEntries([string]$Key = 'HKCU:\Environment') {
    $item = Get-Item -LiteralPath $Key -ErrorAction SilentlyContinue
    if (-not $item) { return @() }
    $raw = $item.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    @(([string]$raw).Split(';') | Where-Object { $_ -ne '' })
}

function Test-SamePath([string]$A, [string]$B) {
    [Environment]::ExpandEnvironmentVariables($A).TrimEnd('\') -ieq [Environment]::ExpandEnvironmentVariables($B).TrimEnd('\')
}

function Set-UserPathEntries([string[]]$Entries, [string]$Key = 'HKCU:\Environment') {
    if (-not (Test-Path -LiteralPath $Key)) { New-Item -Path $Key -Force | Out-Null }
    Set-ItemProperty -LiteralPath $Key -Name Path -Value ($Entries -join ';') -Type ExpandString
    Send-EnvironmentChange
}

# Returns $true when the folder was added, $false when it was already there.
function Add-UserPathEntry([string]$Dir, [string]$Key = 'HKCU:\Environment') {
    $entries = Get-UserPathEntries $Key
    foreach ($e in $entries) { if (Test-SamePath $e $Dir) { return $false } }
    Set-UserPathEntries (@($entries) + $Dir) $Key
    $true
}

# Tells Explorer (and new terminals) that the environment changed; best effort.
function Send-EnvironmentChange {
    if ($env:GITOODO_TEST_NO_BROADCAST -eq '1') { return }
    try {
        if (-not ('GitoodoEnv' -as [type])) {
            Add-Type -Namespace '' -Name GitoodoEnv -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam,
    uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@
        }
        $result = [UIntPtr]::Zero
        [void][GitoodoEnv]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 2000, [ref]$result)
    } catch { Write-Verbose "environment broadcast failed: $_" }
}

# --- Install --------------------------------------------------------------------------------

function Get-Installed {
    $item = Get-ItemProperty -LiteralPath $GitoodoUninstallKey -ErrorAction SilentlyContinue
    if (-not $item) { return $null }
    $dir = ([string]$item.InstallLocation).Trim('"')
    $main = [string]$item.MainBinaryName
    if (-not $main) { $main = 'gitoodo-app.exe' }
    [pscustomobject]@{ Dir = $dir; Main = $main; Version = [string]$item.DisplayVersion }
}

function Get-ProcessesBelow([string]$Dir) {
    if (-not $Dir) { return @() }
    $prefix = $Dir.TrimEnd('\') + '\'
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
            $p = $null; try { $p = $_.Path } catch { }
            $p -and $p.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)
        })
}

function Test-Elevated {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    ([Security.Principal.WindowsPrincipal]$id).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

# --- MSIX ---------------------------------------------------------------------------------

function Get-InstalledPackage([string]$Name = $GitoodoPackageName) {
    try { Get-AppxPackage -Name $Name -ErrorAction Stop | Select-Object -First 1 } catch { $null }
}

# Settings folder for install.json: the former identifier's while only that one exists, so the
# app moves it as a whole instead of leaving it behind next to a new one.
function Get-ConfigDir {
    $config = Join-Path $env:APPDATA $GitoodoIdentifier
    $legacy = Join-Path $env:APPDATA $GitoodoLegacyIdentifier
    if (-not (Test-Path -LiteralPath $config) -and (Test-Path -LiteralPath $legacy)) { return $legacy }
    $config
}

# The publisher an MSIX's signature must name, as the package's Identity Publisher (the
# certificate subject); the CN is compared like a setup's publisher.
function Get-SubjectCn([string]$Subject) {
    if ($Subject -match '(?:^|,\s*)CN=("(?:[^"]|"")*"|[^,]*)') { return $Matches[1].Trim('"') }
    ''
}

# The setup install's own parts that an MSIX install replaces: the uninstaller runs with /UPDATE
# (keeps the background service, which runs its own CLI copy, settings and tokens), then the
# install folder, its links, the `bin` folder and its PATH entry go.
function Remove-SetupInstall($Installed) {
    Write-Gitoodo "replacing the setup install in $($Installed.Dir) with the MSIX (settings, tokens and services stay)"
    $uninstaller = Join-Path $Installed.Dir 'uninstall.exe'
    if (Test-Path -LiteralPath $uninstaller) {
        $p = Start-Process -FilePath $uninstaller -ArgumentList '/S', '/UPDATE', "_?=$($Installed.Dir)" -Wait -PassThru
        if ($p.ExitCode -ne 0) { Write-Gitoodo "the setup's uninstaller reported $($p.ExitCode); removing its files directly" }
    }
    Remove-Item -LiteralPath $GitoodoUninstallKey -Recurse -Force -ErrorAction SilentlyContinue
    foreach ($dir in @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop'))) {
        Remove-Item -LiteralPath (Join-Path $dir "$GitoodoProduct.lnk") -Force -ErrorAction SilentlyContinue
    }
    $bin = Join-Path $Installed.Dir 'bin'
    $entries = @(Get-UserPathEntries)
    $kept = @($entries | Where-Object { -not (Test-SamePath $_ $bin) })
    if ($kept.Count -ne $entries.Count) { Set-UserPathEntries $kept }
    Remove-Item -LiteralPath $Installed.Dir -Recurse -Force -ErrorAction SilentlyContinue
}

function Install-Msix([string]$Path, $Sig, [string]$Version, [string]$AppInstaller, [bool]$AllowUnsigned, [bool]$AutoUpdate) {
    $setupInstall = Get-Installed
    if ($setupInstall -and $setupInstall.Dir) {
        $running = Get-ProcessesBelow $setupInstall.Dir
        if ($running.Count) { $running | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 500 }
        Remove-SetupInstall $setupInstall
    }
    $before = Get-InstalledPackage
    $legacy = Get-InstalledPackage $GitoodoLegacyIdentifier
    $wasRunning = $false
    foreach ($pkg in @($before, $legacy)) {
        if ($pkg -and @(Get-ProcessesBelow $pkg.InstallLocation | Where-Object { $_.Path -like '*\gitoodo-app.exe' }).Count -gt 0) {
            $wasRunning = $true
        }
    }
    Write-Gitoodo 'installing the MSIX package'
    $add = @{ Path = $Path; ForceApplicationShutdown = $true; ErrorAction = 'Stop' }
    if ($Sig.Status -eq 'NotSigned' -and $AllowUnsigned) { $add.AllowUnsigned = $true }
    Add-AppxPackage @add
    $after = Get-InstalledPackage
    if (-not $after) { throw 'Windows reported success, but the Gitoodo package is not installed' }
    if ($legacy) {
        # Write virtualization is off (AppxManifest), so settings, logs and tokens live outside the
        # package and stay; the new app moves them on its first start.
        Write-Gitoodo "removing the package of the former identifier ($($legacy.PackageFamilyName))"
        try { Remove-AppxPackage -Package $legacy.PackageFullName -ErrorAction Stop }
        catch { Write-Gitoodo "warning: could not remove $($legacy.PackageFullName): $($_.Exception.Message)" }
    }
    if ($Sig.Status -eq 'Valid' -and -not ((Get-SubjectCn $after.Publisher) -ieq $Sig.Name)) {
        throw "the installed package names the publisher '$($after.Publisher)', the signature '$($Sig.Name)'"
    }
    $installed = ([version]$after.Version).ToString(3)
    if ($Version -and $installed -ne $Version) { throw "Windows installed $installed, the release is $Version" }
    if ($before) { Write-Gitoodo "updated Gitoodo $(([version]$before.Version).ToString(3)) -> $installed (MSIX)" }
    else { Write-Gitoodo "installed Gitoodo $installed (MSIX, package $($after.PackageFamilyName))" }

    # Updates from the release's App Installer file (Windows checks on launch and in the
    # background; a package update must carry the same publisher's signature).
    if ($AutoUpdate -and $AppInstaller -and $Sig.Status -eq 'Valid') {
        if (Get-Command Set-AppxPackageAutoUpdateSettings -ErrorAction SilentlyContinue) {
            try {
                Set-AppxPackageAutoUpdateSettings -PackageFamilyName $after.PackageFamilyName -AppInstallerUri $AppInstaller `
                    -CheckOnLaunch -HoursBetweenUpdateChecks 24 -ShowPrompt -EnableAutomaticBackgroundTask -ErrorAction Stop
                Write-Gitoodo "automatic updates from $AppInstaller"
            } catch { Write-Gitoodo "note: automatic updates not set up ($($_.Exception.Message)); run this installer again to update" }
        } else { Write-Gitoodo 'note: this Windows cannot set up automatic updates for the package; run this installer again to update' }
    }

    $alias = Join-Path $env:LOCALAPPDATA "Microsoft\WindowsApps\gitoodo.exe"
    if (Test-Path -LiteralPath $alias) { Write-Gitoodo 'the gitoodo command is ready (new terminals see it)' }
    else { Write-Gitoodo "warning: the gitoodo command alias is missing; check Settings > Apps > Advanced app settings > App execution aliases" }

    # Record what was installed, for uninstall.ps1.
    $config = Get-ConfigDir
    New-Item -ItemType Directory -Force -Path $config | Out-Null
    $state = [ordered]@{ kind = 'msix'; package = $after.PackageFamilyName; version = $installed; app = ''; bin = ''; path_added = $false }
    [IO.File]::WriteAllText((Join-Path $config 'install.json'), ($state | ConvertTo-Json -Compress) + "`n")
    [pscustomobject]@{ Launch = "shell:AppsFolder\$($after.PackageFamilyName)!Gitoodo"; WasRunning = $wasRunning }
}

# --- Setup --------------------------------------------------------------------------------

function Install-Setup([string]$Path, $Sig, [string]$Version, [bool]$NoPath) {
    foreach ($pkg in @((Get-InstalledPackage), (Get-InstalledPackage $GitoodoLegacyIdentifier))) {
        if (-not $pkg) { continue }
        # Windows removes the package cleanly; settings, tokens and the services (which run their
        # own CLI copy) stay for the setup install.
        Write-Gitoodo 'replacing the MSIX install with the setup (settings, tokens and services stay)'
        Remove-AppxPackage -Package $pkg.PackageFullName -ErrorAction Stop
    }
    # Replace a running copy: stop the app and anything it started from the install folder.
    $before = Get-Installed
    $wasRunning = $false
    if ($before -and $before.Dir) {
        $running = Get-ProcessesBelow $before.Dir
        if ($running.Count -gt 0) {
            $wasRunning = @($running | Where-Object { $_.Path -like "*\$($before.Main)" }).Count -gt 0
            Write-Gitoodo 'closing the running Gitoodo'
            $running | Stop-Process -Force -ErrorAction SilentlyContinue
            foreach ($i in 1..20) { if ((Get-ProcessesBelow $before.Dir).Count -eq 0) { break }; Start-Sleep -Milliseconds 250 }
        }
    }

    Write-Gitoodo 'running the setup'
    $proc = Start-Process -FilePath $Path -ArgumentList '/S' -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "the setup failed (exit code $($proc.ExitCode))" }
    $after = Get-Installed
    if (-not $after -or -not (Test-Path -LiteralPath (Join-Path $after.Dir 'gitoodo.exe'))) {
        throw 'the setup finished, but Gitoodo is not installed'
    }
    $cli = Join-Path $after.Dir 'gitoodo.exe'
    if ($Sig.Status -eq 'Valid') {
        # The setup's publisher signs what it installs, too.
        foreach ($file in @($cli, (Join-Path $after.Dir $after.Main))) {
            $inner = Get-SignatureFacts $file
            $innerProblem = Get-SignatureProblem $inner.Status $inner.Name $inner.Thumbprint $Sig.Name @($Sig.Thumbprint) $false
            if ($innerProblem) { throw "$(Split-Path -Leaf $file): $innerProblem" }
        }
    }
    $installedVersion = $after.Version
    if ($Version -and $installedVersion -and $installedVersion -ne $Version) {
        throw "the setup installed $installedVersion, the release is $Version"
    }
    if ($before) { Write-Gitoodo "updated Gitoodo $($before.Version) -> $installedVersion in $($after.Dir)" }
    else { Write-Gitoodo "installed Gitoodo $installedVersion to $($after.Dir)" }

    # The command line: a copy of the bundled CLI in <install>\bin, alone on the PATH (the install
    # folder itself also holds uninstall.exe). The setup refreshes the copy on every update.
    $bin = Join-Path $after.Dir 'bin'
    $pathAdded = $false
    if (-not $NoPath) {
        New-Item -ItemType Directory -Force -Path $bin | Out-Null
        Copy-Item -LiteralPath $cli -Destination (Join-Path $bin 'gitoodo.exe') -Force
        $pathAdded = Add-UserPathEntry $bin
        if ($pathAdded) { Write-Gitoodo "added $bin to your PATH (new terminals see it)" }
        if (-not (($env:Path -split ';') | Where-Object { $_ -and (Test-SamePath $_ $bin) })) {
            $env:Path = "$env:Path;$bin"
        }
    }

    # Record what was installed where, for uninstall.ps1.
    $config = Get-ConfigDir
    New-Item -ItemType Directory -Force -Path $config | Out-Null
    $state = [ordered]@{ kind = 'setup'; app = $after.Dir; bin = $(if ($NoPath) { '' } else { $bin }); version = $installedVersion }
    $previous = Join-Path $config 'install.json'
    if (Test-Path -LiteralPath $previous) {
        try { if ((Get-Content -Raw -LiteralPath $previous | ConvertFrom-Json).path_added) { $pathAdded = $true } } catch { }
    }
    $state.path_added = $pathAdded
    [IO.File]::WriteAllText($previous, ($state | ConvertTo-Json -Compress) + "`n")
    [pscustomobject]@{ Launch = (Join-Path $after.Dir $after.Main); WasRunning = $wasRunning }
}

# --- Main ---------------------------------------------------------------------------------

function Install-Gitoodo {
    $onWindows = [Environment]::OSVersion.Platform -eq 'Win32NT'
    if (-not $onWindows) { throw 'this installer is for Windows; on macOS use install.sh (see the README)' }
    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
    if ($arch -notin @('AMD64', 'ARM64')) { throw "Gitoodo needs 64-bit Windows (this is $arch)" }
    if ($arch -eq 'ARM64') { Write-Gitoodo 'Windows on Arm: the x64 build runs under emulation' }
    $elevated = Test-Elevated
    if ($elevated) { Write-Gitoodo 'note: this shell runs as administrator; Gitoodo installs for this user only and is not started from here' }

    $allowUnsigned = $AllowUnsigned.IsPresent -or (Test-Truthy $env:GITOODO_ALLOW_UNSIGNED)
    $noOpen = $NoOpen.IsPresent -or (Test-Truthy $env:GITOODO_NO_OPEN) -or $elevated
    $noPath = $NoPath.IsPresent -or (Test-Truthy $env:GITOODO_NO_PATH)
    $autoUpdate = -not ($NoAutoUpdate.IsPresent -or (Test-Truthy $env:GITOODO_NO_AUTO_UPDATE))
    $want = if ($Package) { $Package } else { 'auto' }
    $expectedSigner = if ($Signer) { $Signer } else { $GitoodoSigner }
    # A -Signer of your own (a fork's certificate) is not held to the release's issuer.
    $expectedIssuers = if ($Signer) { @() } else { $GitoodoSignerIssuers }
    $base = if ($ReleaseUrl) { $ReleaseUrl.TrimEnd('/') } else { $GitoodoReleaseUrl }
    if (-not $Setup -and -not (Test-ReleaseBase $base)) { throw "release URL must be https (http only from this machine): $base" }

    $work = Join-Path ([IO.Path]::GetTempPath()) ("gitoodo-install-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $appInstaller = ''
        if ($Setup) {
            if (-not (Test-Path -LiteralPath $Setup -PathType Leaf)) { throw "installer not found: $Setup" }
            $setupPath = (Resolve-Path -LiteralPath $Setup).ProviderPath
            $kind = Get-InstallerKind (Split-Path -Leaf $setupPath)
            if (-not $kind) { throw "not a Gitoodo installer name: $(Split-Path -Leaf $setupPath)" }
            $manifestPath = Join-Path (Split-Path $setupPath) 'releases.json'
            if (Test-Path -LiteralPath $manifestPath) {
                $entry = Get-ManifestEntry (Get-Content -Raw -LiteralPath $manifestPath | ConvertFrom-Json) $kind
                if ($entry.File -ne (Split-Path -Leaf $setupPath)) { throw "releases.json names $($entry.File), not $(Split-Path -Leaf $setupPath)" }
                $expected = $entry.Sha256; $version = $entry.Version; $appInstaller = $entry.AppInstaller
            } elseif (Test-Path -LiteralPath "$setupPath.sha256") {
                $expected = ((Get-Content -Raw -LiteralPath "$setupPath.sha256").Trim() -split '\s+')[0].ToLowerInvariant()
                $version = ''
            } else { throw "neither releases.json nor $(Split-Path -Leaf $setupPath).sha256 lies beside the installer" }
        } else {
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
            $oldProgress = $ProgressPreference; $ProgressPreference = 'SilentlyContinue'
            try {
                Write-Gitoodo "reading $base/releases.json"
                $manifestFile = Join-Path $work 'releases.json'
                Invoke-WebRequest -UseBasicParsing -Uri "$base/releases.json" -OutFile $manifestFile
                $entry = Get-ManifestEntry (Get-Content -Raw -LiteralPath $manifestFile | ConvertFrom-Json) $want
                $expected = $entry.Sha256; $version = $entry.Version; $kind = $entry.Kind; $appInstaller = $entry.AppInstaller
                $setupPath = Join-Path $work $entry.File
                Write-Gitoodo "downloading $($entry.File)"
                Invoke-WebRequest -UseBasicParsing -Uri "$base/$($entry.File)" -OutFile $setupPath
            } finally { $ProgressPreference = $oldProgress }
        }

        $actual = Get-FileSha256 $setupPath
        if ($actual -ne $expected) { throw 'checksum mismatch, nothing was installed' }
        Write-Gitoodo 'checksum ok'

        $sig = Get-SignatureFacts $setupPath
        $problem = Get-SignatureProblem $sig.Status $sig.Name $sig.Thumbprint $expectedSigner @($GitoodoSignerThumbprint, $Thumbprint) $allowUnsigned $sig.Issuer $expectedIssuers
        if ($problem) { throw "nothing was installed: $problem" }
        if ($sig.Status -eq 'NotSigned') {
            Write-Gitoodo "warning: installing an UNSIGNED $kind (GITOODO_ALLOW_UNSIGNED); only the checksum vouches for it"
        } else {
            Write-Gitoodo "publisher ok: $($sig.Name)"
        }

        if ($kind -eq 'msix') {
            $done = Install-Msix $setupPath $sig $version $appInstaller $allowUnsigned $autoUpdate
        } else {
            $done = Install-Setup $setupPath $sig $version $noPath
        }

        # A registered background service runs its own CLI copy; the app refreshes that copy and
        # restarts the service on launch (#529), so opening the app finishes the update.
        if (-not $noOpen) { Start-Process -FilePath $done.Launch | Out-Null }
        if ($done.WasRunning -and -not $noOpen) { Write-Gitoodo 'updated; Gitoodo restarted' }
        elseif ($noOpen) { Write-Gitoodo 'done. Open Gitoodo from the Start menu.' }
        else { Write-Gitoodo 'done. Gitoodo is in the notification area; open Settings to add an account or set up the orchestrator.' }
        Write-Gitoodo "remove it again with: $GitoodoUninstallCommand"
    } finally {
        Remove-Item -Recurse -Force -LiteralPath $work -ErrorAction SilentlyContinue
    }
}

# Test hook (scripts/install-windows.test.ps1): load the functions only.
if ($env:GITOODO_INSTALL_LIBRARY -ne '1') {
    try {
        Install-Gitoodo
    } catch {
        Write-Host "gitoodo: error: $($_.Exception.Message)" -ForegroundColor Red
    if ($env:GITOODO_DEBUG -eq '1') { Write-Host $_.ScriptStackTrace }
        # `exit` would close the window of `irm | iex`; only a script file run reports a code.
        if ($PSCommandPath -and $MyInvocation.InvocationName -ne '.') { exit 1 }
    }
}
