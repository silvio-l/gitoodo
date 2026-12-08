# Packs Gitoodo as an MSIX with the Windows SDK's MakeAppx (unsigned; sign it afterwards).
#   -Variant store   the Microsoft Store build (default): `store` feature, no CLI
#   -Variant direct  the direct download (docs/release.md): the regular build with the bundled
#                    `gitoodo` CLI, AppxManifest.direct.template.xml. scripts/release-windows.ps1
#                    calls it with -SkipBuild after the setup build, so setup and MSIX carry the
#                    same (signed) binaries.
# -Publisher must equal the subject of the certificate that signs the package. The defaults are
# local test values with Microsoft's unsigned-testing OID: never for a submission or a release.
param(
    [ValidateSet('store', 'direct')][string]$Variant = 'store',
    [string]$IdentityName = '',
    [string]$Publisher = 'CN=Gitoodo Local Test, OID.2.25.311729368913984317654407730594956997722=1',
    [string]$PublisherDisplayName = 'Gitoodo Local Test',
    [string]$OutFile = '',
    # direct: the CLI to pack (default: the copy Tauri puts beside the app).
    [string]$Cli = '',
    [switch]$SkipBuild,
    [switch]$NoUsageStatistics
)
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot)
# The direct download's package identity is the app identifier (src-tauri/tauri.conf.json).
if (!$IdentityName) {
    $IdentityName = if ($Variant -eq 'direct') { (Get-Content (Join-Path $root 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).identifier } else { 'Gitoodo.LocalTest' }
}
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$sdk) { throw 'Install the Windows SDK (MakeAppx) first.' }
Push-Location $root
try {
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    if (!$SkipBuild) {
        if ($Variant -eq 'direct') {
            throw 'Build the direct variant with scripts/release-windows.ps1 (it packs the MSIX itself).'
        }
        # Usage statistics site "Gitoodo App": only for a package with
        # the real store identity, never for the local test identity. An explicitly set
        # GITOODO_MATOMO_SITE_ID wins; -NoUsageStatistics builds without any.
        if ($NoUsageStatistics) {
            Remove-Item Env:GITOODO_MATOMO_SITE_ID -ErrorAction SilentlyContinue
        } elseif ($IdentityName -ne 'Gitoodo.LocalTest' -and $null -eq $env:GITOODO_MATOMO_SITE_ID) {
            $env:GITOODO_MATOMO_SITE_ID = '17'
        }
        & npm.cmd run tauri build -- --features store --no-bundle
        if ($LASTEXITCODE) { throw 'Store build failed.' }
    }
    $msixDir = Join-Path $targetDir 'msix'
    # A fresh staging directory prevents stale binaries from entering the package.
    $stage = Join-Path $msixDir ([guid]::NewGuid().ToString())
    New-Item -ItemType Directory -Path "$stage\Assets" -Force | Out-Null
    Copy-Item "$targetDir\release\gitoodo-app.exe" $stage
    $template = "$PSScriptRoot\AppxManifest.template.xml"
    if ($Variant -eq 'direct') {
        # Tauri copies the sidecar beside the app as gitoodo.exe; the alias and the services use it.
        if (!$Cli) { $Cli = "$targetDir\release\gitoodo.exe" }
        if (!(Test-Path $Cli)) { throw "No CLI at $Cli." }
        Copy-Item $Cli "$stage\gitoodo.exe"
        $template = "$PSScriptRoot\AppxManifest.direct.template.xml"
    }
    foreach ($asset in 'StoreLogo.png', 'Square150x150Logo.png', 'Square44x44Logo.png') {
        Copy-Item "src-tauri\icons\$asset" "$stage\Assets"
    }
    $version = (Get-Content 'src-tauri\tauri.conf.json' -Raw | ConvertFrom-Json).version
    $manifest = Get-Content $template -Raw
    foreach ($replacement in @{
        IDENTITY_NAME = $IdentityName; PUBLISHER = $Publisher
        PUBLISHER_DISPLAY_NAME = $PublisherDisplayName; VERSION = $version
    }.GetEnumerator()) {
        $manifest = $manifest.Replace("@$($replacement.Key)@", [System.Security.SecurityElement]::Escape($replacement.Value))
    }
    Set-Content "$stage\AppxManifest.xml" $manifest -Encoding utf8
    $package = if ($OutFile) { $OutFile } elseif ($Variant -eq 'direct') { Join-Path $msixDir 'Gitoodo-direct.msix' } else { Join-Path $msixDir 'Gitoodo.msix' }
    & $sdk.FullName pack /d $stage /p $package /o
    if ($LASTEXITCODE) { throw 'MakeAppx validation/packaging failed.' }
    Write-Output "Unsigned MSIX: $package"
    Write-Output "Staging manifest: $stage\AppxManifest.xml"
} finally {
    Pop-Location
}
