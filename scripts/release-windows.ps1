# Builds the Windows release (docs/release.md): the direct build with the bundled CLI, packed twice
# from the same binaries and copied to target\release\dist\ with a .sha256 each:
#   Gitoodo-<version>-windows-x64.msix        MSIX: per user, no admin, clean removal by Windows,
#                                             `gitoodo` through an execution alias
#   Gitoodo.appinstaller                      App Installer file: installs the MSIX and keeps it
#                                             updated (it always names the newest release)
#   Gitoodo-<version>-windows-x64-setup.exe   per-user NSIS setup (fallback, see docs/release.md)
# Copy them into the macOS dist folder and run scripts/release-manifest.py there; install.ps1
# (#564) reads names and SHA-256 from that releases.json and checks the publisher.
#
# Code signing (needed for a usable MSIX, recommended for the setup): -SignCommand is handed to
# Tauri as bundle.windows.signCommand; Tauri runs it for the app, the CLI, the uninstaller and the
# setup, with %1 standing for the file; this script runs it for the MSIX as well. Examples:
#   -SignCommand 'trusted-signing-cli -e https://weu.codesigning.azure.net -a <account> -c <profile> %1'
#   -SignCommand 'signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /sha1 <thumbprint> %1'
# The MSIX's publisher must equal the certificate's subject; it is read from the signed app, or
# given with -MsixPublisher. Without -SignCommand everything is unsigned: SmartScreen warns on the
# setup, and the MSIX carries the unsigned-testing publisher (only for -AllowUnsigned tests).
# Usage (PowerShell, repository root, after npm ci):
#   ./scripts/release-windows.ps1 [-SignCommand '...'] [-MsixPublisher 'CN=...'] [-NoMsix]
#   -ReleaseBase  where the release's files are published (the .appinstaller's links); default
#                 https://github.com/silvio-l/gitoodo/releases, GITOODO_RELEASE_BASE as for the
#                 manifest (…/releases/download), or a local test server (docs/release.md)
param(
    [string]$SignCommand = '',
    [string]$MsixPublisher = '',
    [string]$MsixPublisherDisplayName = 'Silvio Lindstedt',
    [string]$ReleaseBase = '',
    [switch]$NoMsix
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    $triple = 'x86_64-pc-windows-msvc'
    # The CLI beside the app (#355): the app installs the background service from it.
    & cargo build --release -p gitoodo-cli --target $triple
    if ($LASTEXITCODE) { throw 'CLI build failed.' }
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    New-Item -ItemType Directory -Force 'src-tauri\binaries' | Out-Null
    Copy-Item "$targetDir\$triple\release\gitoodo.exe" "src-tauri\binaries\gitoodo-$triple.exe" -Force

    # Usage statistics site "Gitoodo App", as in the macOS release.
    if ($null -eq $env:GITOODO_MATOMO_SITE_ID) { $env:GITOODO_MATOMO_SITE_ID = '17' }

    $nsisDir = "$targetDir\release\bundle\nsis"
    if (Test-Path $nsisDir) { Remove-Item -Recurse -Force $nsisDir }
    $buildArgs = @('run', 'tauri', 'build', '--', '--bundles', 'nsis',
        '--config', 'src-tauri/tauri.sidecar.conf.json')
    $overlay = $null
    if ($SignCommand) {
        $overlay = Join-Path ([IO.Path]::GetTempPath()) "gitoodo-sign-$([guid]::NewGuid()).json"
        @{ bundle = @{ windows = @{ signCommand = $SignCommand } } } | ConvertTo-Json -Depth 5 |
            Set-Content $overlay -Encoding utf8
        $buildArgs += @('--config', $overlay)
    }
    & npm.cmd @buildArgs
    $failed = $LASTEXITCODE
    if ($overlay) { Remove-Item $overlay -ErrorAction SilentlyContinue }
    if ($failed) { throw 'Tauri build failed.' }

    $tauriConf = Get-Content 'src-tauri\tauri.conf.json' -Raw | ConvertFrom-Json
    $version = $tauriConf.version
    $built = Get-ChildItem $nsisDir -Filter "*_${version}_x64-setup.exe" | Select-Object -First 1
    if (!$built) { throw "No setup for $version in $nsisDir." }
    $dist = "$targetDir\release\dist"
    New-Item -ItemType Directory -Force $dist | Out-Null
    $asset = "Gitoodo-$version-windows-x64-setup.exe"
    Copy-Item $built.FullName "$dist\$asset" -Force
    $hash = (Get-FileHash "$dist\$asset" -Algorithm SHA256).Hash.ToLowerInvariant()
    # Same format as shasum on macOS, without a byte order mark.
    [IO.File]::WriteAllText("$dist\$asset.sha256", "$hash  $asset`n")

    $files = @($asset)

    # The CLI alone, for Windows worker machines (#958, remote_version.rs): the assistant downloads
    # gitoodo-<triple> and places it at ~\.local\bin\gitoodo.exe there. Taken from
    # src-tauri\binaries, the copy Tauri signs.
    $remoteCli = "gitoodo-$triple"
    Copy-Item "$root\src-tauri\binaries\gitoodo-$triple.exe" "$dist\$remoteCli" -Force
    $cliHash = (Get-FileHash "$dist\$remoteCli" -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$dist\$remoteCli.sha256", "$cliHash  $remoteCli`n")
    $files += $remoteCli

    if (!$NoMsix) {
        # The MSIX from the same binaries (src-tauri/windows/package.ps1). Tauri signs the CLI in
        # src-tauri\binaries (the copy beside the app predates that) and signs the app only while it
        # carries the setup's bundle type; afterwards it puts back the unsigned, unpatched build.
        # So the CLI comes from src-tauri\binaries, and the app is signed here once more.
        $appExe = "$targetDir\release\gitoodo-app.exe"
        $cliExe = "$root\src-tauri\binaries\gitoodo-$triple.exe"
        if ($SignCommand -and (Get-AuthenticodeSignature $appExe).Status -ne 'Valid') {
            & cmd.exe /d /c ($SignCommand.Replace('%1', '"' + $appExe + '"'))
            if ($LASTEXITCODE) { throw 'Signing the app for the MSIX failed.' }
        }
        $app = Get-AuthenticodeSignature $appExe
        if ($SignCommand -and (Get-AuthenticodeSignature $cliExe).Status -ne 'Valid') {
            throw 'The CLI in src-tauri\binaries is not validly signed.'
        }
        $publisher = $MsixPublisher
        if (!$publisher -and $SignCommand) {
            if ($app.Status -ne 'Valid') { throw "The app is not validly signed ($($app.Status)); give -MsixPublisher." }
            $publisher = $app.SignerCertificate.Subject
        }
        if (!$publisher) { $publisher = 'CN=Gitoodo Unsigned Test, OID.2.25.311729368913984317654407730594956997722=1' }
        $msix = "Gitoodo-$version-windows-x64.msix"
        Remove-Item "$dist\$msix" -ErrorAction SilentlyContinue
        & "$root\src-tauri\windows\package.ps1" -Variant direct -SkipBuild -Cli $cliExe -Publisher $publisher `
            -PublisherDisplayName $MsixPublisherDisplayName -OutFile "$dist\$msix" | Out-Null
        if (!(Test-Path "$dist\$msix")) { throw 'MSIX packaging failed.' }
        Get-ChildItem "$targetDir\msix" -Directory -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force
        if ($SignCommand) {
            $quoted = '"' + "$dist\$msix" + '"'
            & cmd.exe /d /c ($SignCommand.Replace('%1', $quoted))
            if ($LASTEXITCODE) { throw 'Signing the MSIX failed.' }
            $msixSig = Get-AuthenticodeSignature "$dist\$msix"
            if ($msixSig.Status -ne 'Valid' -or $msixSig.SignerCertificate.Subject -ne $publisher) {
                throw "The MSIX signature is $($msixSig.Status) by '$($msixSig.SignerCertificate.Subject)', the manifest names '$publisher'."
            }
        }
        $msixHash = (Get-FileHash "$dist\$msix" -Algorithm SHA256).Hash.ToLowerInvariant()
        [IO.File]::WriteAllText("$dist\$msix.sha256", "$msixHash  $msix`n")
        $files += $msix

        # App Installer file: a stable name, so releases/latest/download/Gitoodo.appinstaller always
        # names the newest MSIX; Windows checks it on launch and in the background and updates.
        $base = if ($ReleaseBase) { $ReleaseBase.TrimEnd('/') }
            elseif ($env:GITOODO_RELEASE_BASE) { $env:GITOODO_RELEASE_BASE.TrimEnd('/') -replace '/download$', '' }
            else { 'https://github.com/silvio-l/gitoodo/releases' }
        $esc = { param($v) [Security.SecurityElement]::Escape($v) }
        $appInstaller = @"
<?xml version="1.0" encoding="utf-8"?>
<AppInstaller xmlns="http://schemas.microsoft.com/appx/appinstaller/2018"
  Version="$version.0" Uri="$(& $esc "$base/latest/download/Gitoodo.appinstaller")">
  <MainPackage Name="$(& $esc $tauriConf.identifier)" Publisher="$(& $esc $publisher)" Version="$version.0"
    ProcessorArchitecture="x64" Uri="$(& $esc "$base/download/v$version/$msix")" />
  <UpdateSettings>
    <OnLaunch HoursBetweenUpdateChecks="24" ShowPrompt="true" UpdateBlocksActivation="false" />
    <AutomaticBackgroundTask />
  </UpdateSettings>
</AppInstaller>
"@
        [IO.File]::WriteAllText("$dist\Gitoodo.appinstaller", $appInstaller)
        $aiHash = (Get-FileHash "$dist\Gitoodo.appinstaller" -Algorithm SHA256).Hash.ToLowerInvariant()
        [IO.File]::WriteAllText("$dist\Gitoodo.appinstaller.sha256", "$aiHash  Gitoodo.appinstaller`n")
        $files += 'Gitoodo.appinstaller'
    }

    Write-Output "release $version in ${dist}:"
    foreach ($file in $files) {
        $signature = Get-AuthenticodeSignature "$dist\$file"
        $sha = (Get-Content -Raw "$dist\$file.sha256").Split(' ')[0]
        Write-Output "  $file ($((Get-Item "$dist\$file").Length) bytes)"
        Write-Output "    sha256 $sha"
        if ($file -notlike '*.appinstaller') {
            Write-Output "    signature: $($signature.Status) $($signature.SignerCertificate.Subject)"
        }
    }
    Write-Output "  commit: $(& git rev-parse HEAD)"
} finally {
    Pop-Location
}
