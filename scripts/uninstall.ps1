# Removes Gitoodo from Windows without leftovers (#564):
#   irm https://gitoodo.com/uninstall.ps1 | iex
# Stops the app and the background services, removes the scheduled tasks, the app (the MSIX
# package, or the setup install through its silent uninstaller), the `gitoodo` command and its
# PATH entry or execution alias, settings, caches, logs, WebView data,
# the stored tokens in Credential Manager, the autostart entry, the agent skills and what the former
# desktop helper left. The coding assistants and Agent Desktop that Gitoodo installed in
# %USERPROFILE%\.local\share\gitoodo\assistants stay (they work without Gitoodo); the script
# names the folder to remove by hand. The worktrees
# of its workers and their local `<prefix>/<n>-...` branches are removed from every working copy
# (your own checkouts too, #771), but only when nothing would be lost: no uncommitted changes and
# no commits that are not on origin. Other branches, stashes and your own changes are never
# touched. The repositories Gitoodo cloned are removed only after asking (or with -RemoveRepos),
# and never when they hold uncommitted or unpushed work. Your own checkouts (a repository's
# "local path") are never removed. Ends with a check that lists anything left.
#
# Options (with `irm | iex` use environment variables, or run
#   & ([scriptblock]::Create((irm https://gitoodo.com/uninstall.ps1))) -DryRun ):
#   -DryRun       GITOODO_DRY_RUN=1       only show what would be removed and kept, change nothing
#   -Check        GITOODO_CHECK=1         only list what is still there
#   -RemoveRepos  GITOODO_REMOVE_REPOS=1  also remove Gitoodo's clones and worktrees (when clean);
#                                         -PurgeRepos is the same (as --purge-repos on macOS)
#   -KeepRepos    GITOODO_KEEP_REPOS=1    keep the working copies without asking; only Gitoodo's
#                                         worktrees and branches are removed from them
#   -Yes          GITOODO_YES=1           do not ask; repositories are kept unless -RemoveRepos
[CmdletBinding()]
param(
    [switch]$DryRun,
    [switch]$Check,
    [Alias('PurgeRepos')][switch]$RemoveRepos,
    [switch]$KeepRepos,
    [switch]$Yes
)

$GitoodoIdentifier = 'de.gitoodo.app'             # crates/core/src/paths.rs (scripts/check-identifier.py)
# Gitoodo 0.1.x used another identifier for its folders and MSIX package (#595); the app moves
# them on its first start, this script removes whatever of it is still there.
$GitoodoLegacyIdentifier = 'online.lindstedt.gitoodo'
$GitoodoIdentifiers = @($GitoodoIdentifier, $GitoodoLegacyIdentifier)
$GitoodoProduct = 'Gitoodo'
$GitoodoUninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Gitoodo'
$GitoodoPackageNames = $GitoodoIdentifiers         # MSIX identity of the direct download, new and former
$GitoodoTasks = @('Daemon', 'Dispatcher')          # below the task folder \Gitoodo\
$GitoodoCredentialSuffix = '.gitoodo'              # keyring target "<account id>.gitoodo"
$GitoodoSkills = @('gitoodo-questions', 'lan-computer-use') # names the app linked to the shared copy
# The desktop helper of the former computer-use skill (replaced by Agent Desktop, #995): one-shot
# scheduled tasks in the root folder, its processes and its folder in the temp folder.
$GitoodoLcuTask = 'lan-computer-use-*'
$GitoodoLcuProcess = 'lcu-agent*'
$GitoodoLcuFolder = 'lan-computer-use'
$Us = [string][char]0x1f                            # field separator, never in a path or branch

function Write-Gitoodo([string]$Text) { Write-Host "gitoodo: $Text" }
function Test-Truthy([string]$Value) { $Value -in @('1', 'true', 'yes') }
function Test-Present([string]$Path) { $Path -and (Test-Path -LiteralPath $Path) }

# --- Settings ---------------------------------------------------------------------------------

function Get-HomeDir { if ($env:USERPROFILE) { $env:USERPROFILE } else { $HOME } }

function Expand-Home([string]$Value) {
    if (-not $Value) { return $Value }
    $h = Get-HomeDir
    if ($Value -eq '~') { return $h }
    if ($Value.StartsWith('~/') -or $Value.StartsWith('~\')) { return (Join-Path $h $Value.Substring(2)).Replace('/', '\') }
    $Value.Replace('/', '\')
}

function Get-ConfigDir {
    if ($env:GITOODO_CONFIG_DIR) { return $env:GITOODO_CONFIG_DIR }
    $config = Join-Path $env:APPDATA $GitoodoIdentifier
    # Settings the app has not moved from the former identifier yet are read where they are.
    $legacy = Join-Path $env:APPDATA $GitoodoLegacyIdentifier
    if (-not (Test-Path -LiteralPath $config) -and (Test-Path -LiteralPath $legacy)) { return $legacy }
    $config
}

function Read-Orchestration {
    $file = Join-Path (Get-ConfigDir) 'orchestration.json'
    if (-not (Test-Path -LiteralPath $file)) { return $null }
    try { Get-Content -Raw -Encoding UTF8 -LiteralPath $file | ConvertFrom-Json } catch { $null }
}

function Get-Setting($Orch, [string]$Key, [string]$Default) {
    $value = $null
    if ($Orch -and $Orch.dispatch) { $value = $Orch.dispatch.$Key }
    if (-not $value) { $value = $Default }
    Expand-Home ([string]$value)
}

# --- Git --------------------------------------------------------------------------------------

function Test-Git { [bool](Get-Command git -ErrorAction SilentlyContinue) }

# Runs git without letting its stderr turn into PowerShell errors; returns code and lines.
function Invoke-Git {
    $ErrorActionPreference = 'Continue'
    $encoding = $null
    try { $encoding = [Console]::OutputEncoding; [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch { }
    try {
        $out = & git @args 2>$null
        [pscustomobject]@{ Code = $LASTEXITCODE; Out = @($out | ForEach-Object { [string]$_ }) }
    } finally {
        if ($encoding) { try { [Console]::OutputEncoding = $encoding } catch { } }
    }
}

function ConvertTo-WinPath([string]$Path) {
    if (-not $Path) { return $Path }
    $p = $Path.Replace('/', '\')
    try { $p = [IO.Path]::GetFullPath($p) } catch { }
    if ($p.Length -gt 3) { $p = $p.TrimEnd('\') }
    $p
}

function Test-ReparsePoint([string]$Path) {
    try { ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) -ne 0 } catch { $false }
}

# Folders holding a `.git` below $Root, at most $MaxDepth levels down; never follows links or
# junctions, skips the folders named in $Prune. -DirOnly: only a .git folder (no worktree file).
function Find-GitTrees([string]$Root, [int]$MaxDepth, [string[]]$Prune = @(), [switch]$DirOnly) {
    $found = New-Object System.Collections.Generic.List[string]
    if (-not (Test-Path -LiteralPath $Root -PathType Container)) { return @() }
    $queue = New-Object System.Collections.Generic.Queue[object]
    $queue.Enqueue(@($Root, 0))
    while ($queue.Count -gt 0) {
        $item = $queue.Dequeue(); $dir = $item[0]; $depth = $item[1]
        $git = Join-Path $dir '.git'
        if (((Test-Path -LiteralPath $git -PathType Container) -or
                (-not $DirOnly -and (Test-Path -LiteralPath $git -PathType Leaf)))) {
            $found.Add($dir)
        }
        if ($depth -ge $MaxDepth - 1) { continue }
        try { $children = [IO.Directory]::GetDirectories($dir) } catch { continue }
        foreach ($child in $children) {
            $name = Split-Path -Leaf $child
            if ($name -eq '.git' -or $Prune -contains $name -or (Test-ReparsePoint $child)) { continue }
            $queue.Enqueue(@($child, $depth + 1))
        }
    }
    $found.ToArray()
}

# --- Gitoodo's worktrees and branches in the working copies (#771) ------------------------------

function Test-IssueBranch([string]$Branch, [string]$Prefix) {
    if (-not $Branch.StartsWith("$Prefix/")) { return $false }
    $Branch.Substring($Prefix.Length + 1) -match '^[0-9]+(-.*)?$'
}

function Test-BelowRoot([string]$Path, [string]$Root) {
    $r = (ConvertTo-WinPath $Root).TrimEnd('\') + '\'
    $p = ConvertTo-WinPath $Path
    $p.Length -gt $r.Length -and $p.StartsWith($r, [StringComparison]::OrdinalIgnoreCase)
}

function Get-WorktreeGitDir([string]$Path) {
    $file = Join-Path $Path '.git'
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { return $null }
    $line = Get-Content -LiteralPath $file -TotalCount 1 -ErrorAction SilentlyContinue
    if ($line -notmatch '^gitdir:\s*(.+)$') { return $null }
    $gitdir = $Matches[1].Trim()
    if (-not [IO.Path]::IsPathRooted($gitdir)) { $gitdir = Join-Path $Path $gitdir }
    ConvertTo-WinPath $gitdir
}

function Test-GitoodoWorktree([string]$Path, [string]$Branch, $Ctx) {
    if ($Branch.StartsWith('agent-session/')) { return $false }
    $gitdir = Get-WorktreeGitDir $Path
    if ($gitdir -and (Test-Path -LiteralPath (Join-Path $gitdir 'gitoodo-owner'))) { return $true }
    (Test-BelowRoot $Path $Ctx.WorktreeRoot) -and (Test-IssueBranch $Branch $Ctx.Prefix)
}

# One record per worktree of checkout $Co (the main one first).
function Get-Worktrees([string]$Co) {
    $r = Invoke-Git -C $Co worktree list --porcelain
    if ($r.Code -ne 0) { return @() }
    $list = New-Object System.Collections.Generic.List[object]
    $cur = $null
    foreach ($line in $r.Out + '') {
        if ($line.StartsWith('worktree ')) {
            if ($cur) { $list.Add($cur) }
            $cur = [pscustomobject]@{ Main = ($list.Count -eq 0); Path = (ConvertTo-WinPath $line.Substring(9)); Branch = ''; Locked = $false; Prunable = $false }
        } elseif ($cur -and $line.StartsWith('branch ')) {
            $cur.Branch = $line.Substring(7) -replace '^refs/heads/', ''
        } elseif ($cur -and $line.StartsWith('locked')) { $cur.Locked = $true }
        elseif ($cur -and $line.StartsWith('prunable')) { $cur.Prunable = $true }
    }
    if ($cur) { $list.Add($cur) }
    $list.ToArray()
}

function Get-Unpushed([string]$Co, [string]$Ref) {
    $r = Invoke-Git -C $Co rev-list --count $Ref --not --remotes=origin
    if ($r.Code -ne 0 -or $r.Out.Count -eq 0) { return 'unknown' }
    $r.Out[0].Trim()
}

function Get-LostInWorktree([string]$Path) {
    $r = Invoke-Git -C $Path status --porcelain
    if ($r.Code -ne 0) { return 'cannot check' }
    if (@($r.Out | Where-Object { $_ }).Count -gt 0) { return 'uncommitted changes' }
    $ahead = Get-Unpushed $Path 'HEAD'
    if ($ahead -ne '0') { return "$ahead commits not on origin" }
    ''
}

# Working copies that may hold Gitoodo's worktrees or branches.
function Get-Checkouts($Ctx) {
    $dirs = New-Object System.Collections.Generic.List[string]
    # Each worker worktree's .git file names its checkout: `gitdir: <checkout>/.git/worktrees/<n>`.
    foreach ($wt in (Find-GitTrees $Ctx.WorktreeRoot 4)) {
        $gitdir = Get-WorktreeGitDir $wt
        if (-not $gitdir) { continue }
        $i = $gitdir.LastIndexOf('\worktrees\', [StringComparison]::OrdinalIgnoreCase)
        if ($i -lt 0) { continue }
        $dirs.Add(($gitdir.Substring(0, $i) -replace '\\\.git$', ''))
    }
    # The clones, the copies in the projects folders and the repositories' own paths.
    foreach ($root in @($Ctx.CloneRoot) + $Ctx.ProjectsFolders) {
        if ($root) { foreach ($d in (Find-GitTrees $root 7 @('node_modules', 'target', 'vendor') -DirOnly)) { $dirs.Add($d) } }
    }
    foreach ($p in $Ctx.LocalPaths) { $dirs.Add($p) }
    $seen = @{}
    $out = New-Object System.Collections.Generic.List[string]
    foreach ($d in $dirs) {
        if (-not $d) { continue }
        if (-not ((Test-Path -LiteralPath (Join-Path $d '.git') -PathType Container) -or (Test-Path -LiteralPath (Join-Path $d 'HEAD')))) { continue }
        $full = ConvertTo-WinPath $d
        $key = $full.ToLowerInvariant()
        if (-not $seen.ContainsKey($key)) { $seen[$key] = 1; $out.Add($full) }
    }
    @($out | Sort-Object)
}

# Mode 'dry' or 'run'; returns "remove  ..." and "keep    ..." lines.
function Invoke-CheckoutCleanup([string]$Mode, [string[]]$Checkouts, $Ctx) {
    if (-not (Test-Git)) { return @() }
    $lines = New-Object System.Collections.Generic.List[string]
    foreach ($co in $Checkouts) {
        if (-not $co) { continue }
        $freed = @{}
        foreach ($w in (Get-Worktrees $co)) {
            if ($w.Main) { continue }
            $label = if ($w.Branch) { $w.Branch } else { 'detached' }
            if ($w.Prunable) {
                $lines.Add("remove  entry     $($w.Path) (folder already gone) in $co")
                if ($w.Branch) { $freed[$w.Branch] = 1 }
                continue
            }
            if (-not (Test-GitoodoWorktree $w.Path $w.Branch $Ctx)) { continue }
            $why = if ($w.Locked) { 'locked' } else { Get-LostInWorktree $w.Path }
            if ($why) { $lines.Add("keep    worktree  $($w.Path) ($label): $why"); continue }
            if ($Mode -eq 'run') {
                $r = Invoke-Git -C $co worktree remove $w.Path.Replace('\', '/')
                if ($r.Code -ne 0) { $lines.Add("keep    worktree  $($w.Path) ($label): git refused to remove it (a program may still use it)"); continue }
            }
            $lines.Add("remove  worktree  $($w.Path) ($label)")
            if ($w.Branch) { $freed[$w.Branch] = 1 }
        }
        if ($Mode -eq 'run') { [void](Invoke-Git -C $co worktree prune) }
        # Branches still checked out stay; in a dry run the ones freed above count as gone.
        $checked = @{}
        foreach ($w in (Get-Worktrees $co)) { if ($w.Branch) { $checked[$w.Branch] = 1 } }
        $refs = Invoke-Git -C $co for-each-ref '--format=%(refname)' "refs/heads/$($Ctx.Prefix)/"
        foreach ($ref in $refs.Out) {
            if (-not $ref) { continue }
            $name = $ref -replace '^refs/heads/', ''
            if (-not (Test-IssueBranch $name $Ctx.Prefix)) { continue }
            if ($checked.ContainsKey($name) -and -not ($Mode -eq 'dry' -and $freed.ContainsKey($name))) { continue }
            $ahead = Get-Unpushed $co $ref
            if ($ahead -ne '0') { $lines.Add("keep    branch    $name in ${co}: $ahead commits not on origin"); continue }
            if ($Mode -eq 'run') {
                $r = Invoke-Git -C $co branch -D $name
                if ($r.Code -ne 0) { $lines.Add("keep    branch    $name in ${co}: git refused to delete it"); continue }
            }
            $lines.Add("remove  branch    $name in $co")
        }
    }
    if ($Mode -eq 'run' -and (Test-Path -LiteralPath $Ctx.WorktreeRoot)) {
        # The emptied `<root>\<repo>` folders.
        foreach ($dir in @(Get-ChildItem -LiteralPath $Ctx.WorktreeRoot -Directory -Force -ErrorAction SilentlyContinue)) {
            if (Test-ReparsePoint $dir.FullName) { continue }
            foreach ($sub in @(Get-ChildItem -LiteralPath $dir.FullName -Directory -Force -ErrorAction SilentlyContinue)) {
                if (-not (Test-ReparsePoint $sub.FullName) -and @(Get-ChildItem -LiteralPath $sub.FullName -Force).Count -eq 0) {
                    Remove-Item -LiteralPath $sub.FullName -Force -ErrorAction SilentlyContinue
                }
            }
            if (@(Get-ChildItem -LiteralPath $dir.FullName -Force).Count -eq 0) { Remove-Item -LiteralPath $dir.FullName -Force -ErrorAction SilentlyContinue }
        }
    }
    $lines.ToArray()
}

function Show-Cleanup([string[]]$Lines, [string]$Removed, [string]$Kept) {
    # An empty list arrives as $null, which a pipeline passes on as one item.
    $Lines = @($Lines | Where-Object { $_ })
    $r = @($Lines | Where-Object { $_.StartsWith('remove  ') } | ForEach-Object { '  ' + $_.Substring(8) })
    $k = @($Lines | Where-Object { $_.StartsWith('keep    ') } | ForEach-Object { '  ' + $_.Substring(8) })
    if ($r.Count) { Write-Gitoodo $Removed; $r | ForEach-Object { Write-Host $_ } }
    if ($k.Count) { Write-Gitoodo $Kept; $k | ForEach-Object { Write-Host $_ } }
}

# --- Repositories: only what Gitoodo cloned, only when nothing would be lost --------------------

function Get-RepoDirs($Ctx) {
    $all = @()
    foreach ($root in @($Ctx.CloneRoot, $Ctx.WorktreeRoot)) { $all += Find-GitTrees $root 3 }
    @($all | Sort-Object -Unique)
}

function Get-UnsafeWork($Ctx) {
    $out = New-Object System.Collections.Generic.List[string]
    foreach ($dir in (Get-RepoDirs $Ctx)) {
        if (-not (Test-Git)) { $out.Add("$dir (git missing, cannot check)"); continue }
        $s = Invoke-Git -C $dir status --porcelain
        if ($s.Code -ne 0 -or @($s.Out | Where-Object { $_ }).Count -gt 0) { $out.Add("$dir (uncommitted changes)"); continue }
        $l = Invoke-Git -C $dir log --branches --not --remotes --oneline -1
        if ($l.Code -ne 0 -or @($l.Out | Where-Object { $_ }).Count -gt 0) { $out.Add("$dir (commits not pushed)") }
    }
    $out.ToArray()
}

# --- The system parts: tasks, credentials, registry, PATH, skills ---------------------------------

function Get-GitoodoTasks {
    try {
        $svc = New-Object -ComObject Schedule.Service
        $svc.Connect()
        $folder = $svc.GetFolder('\Gitoodo')
        @($folder.GetTasks(1) | ForEach-Object { $_.Path })
    } catch { @() }
}

function Remove-GitoodoTasks {
    foreach ($name in $GitoodoTasks) {
        $ErrorActionPreference = 'Continue'
        & schtasks.exe /End /TN "Gitoodo\$name" *> $null
    }
    try {
        $svc = New-Object -ComObject Schedule.Service
        $svc.Connect()
        $folder = $svc.GetFolder('\Gitoodo')
        foreach ($t in @($folder.GetTasks(1))) { try { $t.Stop(0) } catch { }; $folder.DeleteTask($t.Name, 0) }
        try { $svc.GetFolder('\').DeleteFolder('Gitoodo', 0) } catch { }
    } catch { }
}

function Initialize-CredApi {
    if ('GitoodoCred' -as [type]) { return }
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class GitoodoCred {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct CREDENTIAL {
        public int Flags; public int Type; public string TargetName; public string Comment;
        public long LastWritten; public int CredentialBlobSize; public IntPtr CredentialBlob;
        public int Persist; public int AttributeCount; public IntPtr Attributes;
        public string TargetAlias; public string UserName;
    }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredEnumerateW(string filter, int flags, out int count, out IntPtr creds);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredDeleteW(string target, int type, int flags);
    [DllImport("advapi32.dll")]
    static extern void CredFree(IntPtr buffer);
    // Generic credentials whose target is "<user>.<suffix>" with the user name stored beside it,
    // as the keyring crate writes them. Never reads the secret.
    public static List<string> Find(string suffix) {
        var found = new List<string>();
        int count; IntPtr list;
        if (!CredEnumerateW("*" + suffix, 0, out count, out list)) return found;
        try {
            for (int i = 0; i < count; i++) {
                IntPtr p = Marshal.ReadIntPtr(list, i * IntPtr.Size);
                var c = (CREDENTIAL)Marshal.PtrToStructure(p, typeof(CREDENTIAL));
                if (c.Type == 1 && c.TargetName != null && c.UserName != null && c.TargetName == c.UserName + suffix)
                    found.Add(c.TargetName);
            }
        } finally { CredFree(list); }
        return found;
    }
    public static bool Delete(string target) { return CredDeleteW(target, 1, 0); }
}
'@
}

function Get-GitoodoCredentials {
    try { Initialize-CredApi; @([GitoodoCred]::Find($GitoodoCredentialSuffix)) } catch { @() }
}

# HKCU\Software\<publisher>\Gitoodo keys the setup leaves (default value: the install folder).
function Get-ManufacturerKeys([string]$InstallDir) {
    @(Get-ChildItem -LiteralPath 'HKCU:\Software' -ErrorAction SilentlyContinue | ForEach-Object {
            $key = Join-Path $_.PSPath $GitoodoProduct
            if (Test-Path -LiteralPath $key) {
                $value = ([string](Get-Item -LiteralPath $key).GetValue('')).Trim('"').TrimEnd('\')
                if ($value -and ($value -ieq $InstallDir.TrimEnd('\') -or $value -like "*\$GitoodoProduct")) { $key }
            }
        })
}

function Get-RunEntries {
    $out = @()
    foreach ($key in @('HKCU:\Software\Microsoft\Windows\CurrentVersion\Run',
            'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run')) {
        $item = Get-Item -LiteralPath $key -ErrorAction SilentlyContinue
        if ($item -and $item.GetValueNames() -contains $GitoodoProduct) {
            $data = $item.GetValue($GitoodoProduct)
            if ($key -like '*StartupApproved*' -or ([string]$data) -match 'gitoodo') { $out += [pscustomobject]@{ Key = $key; Name = $GitoodoProduct } }
        }
    }
    $out
}

function Get-UserPathRaw {
    $item = Get-Item -LiteralPath 'HKCU:\Environment' -ErrorAction SilentlyContinue
    if (-not $item) { return '' }
    [string]$item.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
}

function Test-SamePath([string]$A, [string]$B) {
    [Environment]::ExpandEnvironmentVariables($A).TrimEnd('\') -ieq [Environment]::ExpandEnvironmentVariables($B).TrimEnd('\')
}

function Get-PathEntries($Ctx) {
    @((Get-UserPathRaw).Split(';') | Where-Object { $_ } | Where-Object {
            $e = $_; @($Ctx.BinDirs | Where-Object { Test-SamePath $e $_ }).Count -gt 0
        })
}

function Remove-PathEntries($Ctx) {
    $raw = Get-UserPathRaw
    $kept = @($raw.Split(';') | Where-Object { $_ } | Where-Object {
            $e = $_; @($Ctx.BinDirs | Where-Object { Test-SamePath $e $_ }).Count -eq 0
        })
    if ($kept.Count -eq @($raw.Split(';') | Where-Object { $_ }).Count) { return }
    Set-ItemProperty -LiteralPath 'HKCU:\Environment' -Name Path -Value ($kept -join ';') -Type ExpandString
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
    } catch { }
}

# Skill folders Gitoodo installed in every assistant's folder: its own skill, every package with
# Gitoodo's manifest (Agent Desktop's skills, the retired lan-computer-use), a link an earlier app
# made from its own skill to the shared copy, and the app's skill backups. A folder of the same
# name without the manifest is the user's own and stays.
function Get-SkillPaths {
    $h = Get-HomeDir
    $codex = if ($env:CODEX_HOME -and [IO.Path]::IsPathRooted($env:CODEX_HOME)) { $env:CODEX_HOME } else { Join-Path $h '.codex' }
    $shared = Join-Path $h '.agents\skills'
    $out = @()
    foreach ($dir in @((Join-Path $h '.claude\skills'), $shared, (Join-Path $h '.gemini\skills'), (Join-Path $codex 'skills'))) {
        if (-not (Test-Path -LiteralPath $dir -PathType Container)) { continue }
        foreach ($item in @(Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue)) {
            $name = $item.Name
            $p = $item.FullName
            if (Test-ReparsePoint $p) {
                if ($name -notin $GitoodoSkills) { continue }
                $target = [string](Get-Item -LiteralPath $p -Force).Target
                if ($target -and (Test-SamePath $target (Join-Path $shared $name))) { $out += $p }
            } elseif ($item.PSIsContainer -and ($name -eq 'gitoodo-questions' -or (Test-Path -LiteralPath (Join-Path $p '.gitoodo-package.json')))) {
                $out += $p
            }
        }
        $backups = Join-Path $dir '.gitoodo-backups'
        if (Test-Path -LiteralPath $backups) { $out += $backups }
    }
    $out
}

function Get-Shortcuts([string]$InstallDir) {
    $out = @()
    $shell = $null
    try { $shell = New-Object -ComObject WScript.Shell } catch { }
    foreach ($dir in @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop'))) {
        $lnk = Join-Path $dir "$GitoodoProduct.lnk"
        if (-not (Test-Path -LiteralPath $lnk)) { continue }
        $target = ''
        if ($shell) { try { $target = $shell.CreateShortcut($lnk).TargetPath } catch { } }
        if (-not $target -or $target -like "$($InstallDir.TrimEnd('\'))\*") { $out += $lnk }
    }
    $out
}

# The MSIX install of the direct download (Windows removes its files, alias and private folder).
function Get-GitoodoPackage {
    @(foreach ($name in $GitoodoPackageNames) { try { @(Get-AppxPackage -Name $name -ErrorAction Stop) } catch { } })
}

function Get-PackageRemains {
    $out = @()
    $apps = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps'
    $alias = Join-Path $apps 'gitoodo.exe'
    # Only the alias of this package: its folder in WindowsApps carries the package family name.
    $families = @(foreach ($name in $GitoodoPackageNames) { Get-ChildItem -LiteralPath $apps -Directory -Filter "$name*" -ErrorAction SilentlyContinue })
    foreach ($f in $families) { $out += $f.FullName }
    if ($families.Count -and (Test-Path -LiteralPath $alias)) { $out += $alias }
    foreach ($name in $GitoodoPackageNames) {
        $out += @(Get-ChildItem -LiteralPath (Join-Path $env:LOCALAPPDATA 'Packages') -Directory -Filter "$name*" -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
    }
    $out
}

# Leftovers of the former desktop helper: its scheduled tasks and processes.
function Get-LcuTasks {
    @(Get-ScheduledTask -TaskPath '\' -TaskName $GitoodoLcuTask -ErrorAction SilentlyContinue | ForEach-Object { $_.TaskName })
}

function Get-LcuProcesses {
    @(Get-Process -Name $GitoodoLcuProcess -ErrorAction SilentlyContinue)
}

# The coding assistants and Agent Desktop Gitoodo installed (crates/core/src/worker_setup.rs) are
# the user's tools now and stay; say where they are, so they can go by hand.
function Show-AssistantsNote {
    $dir = Join-Path (Get-HomeDir) '.local\share\gitoodo\assistants'
    if (-not (Test-Path -LiteralPath $dir)) { return }
    Write-Gitoodo 'kept the coding assistants and Agent Desktop that Gitoodo installed; they work without it:'
    Write-Host "  $dir (launchers in $(Join-Path (Get-HomeDir) '.local\bin'))"
}

function Get-GitoodoProcesses($Ctx) {
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
            $p = $null; try { $p = $_.Path } catch { }
            if (-not $p) { return $false }
            foreach ($dir in @($Ctx.InstallDir) + $Ctx.StableBins + @($Ctx.Packages | ForEach-Object { $_.InstallLocation })) {
                if ($dir -and $p.StartsWith($dir.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) { return $true }
            }
            $false
        })
}

# Removes a folder, or only the link when it is a symbolic link or junction (never its target).
function Remove-Path([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return }
    if (Test-ReparsePoint $Path) {
        if (Test-Path -LiteralPath $Path -PathType Container) { [IO.Directory]::Delete($Path, $false) } else { [IO.File]::Delete($Path) }
        return
    }
    Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
}

# --- Context ----------------------------------------------------------------------------------

function Get-Context {
    $orch = Read-Orchestration
    $local = $env:LOCALAPPDATA
    $installed = Get-ItemProperty -LiteralPath $GitoodoUninstallKey -ErrorAction SilentlyContinue
    $installDir = if ($installed -and $installed.InstallLocation) { ([string]$installed.InstallLocation).Trim('"') } else { Join-Path $local $GitoodoProduct }
    $binDirs = @((Join-Path $installDir 'bin'), (Join-Path (Join-Path $local $GitoodoProduct) 'bin'))
    $record = Join-Path (Get-ConfigDir) 'install.json'
    if (Test-Path -LiteralPath $record) {
        try { $r = Get-Content -Raw -LiteralPath $record | ConvertFrom-Json; if ($r.bin) { $binDirs += [string]$r.bin } } catch { }
    }
    $projects = @()
    $paths = @()
    if ($orch) {
        if ($orch.dispatch -and $orch.dispatch.projects_folders) { $projects = @($orch.dispatch.projects_folders | ForEach-Object { Expand-Home ([string]$_) }) }
        if ($orch.repos) { $paths = @($orch.repos | Where-Object { $_.local_path } | ForEach-Object { Expand-Home ([string]$_.local_path) }) }
    }
    $temp = [IO.Path]::GetTempPath()
    $files = @(
        (Get-ConfigDir)
    ) + @(foreach ($id in $GitoodoIdentifiers) { (Join-Path $env:APPDATA $id), (Join-Path $local $id) }) + @(
        (Join-Path $temp 'gitoodo'),
        (Join-Path $temp 'gitoodo-sessions'),
        (Join-Path $temp $GitoodoLcuFolder)
    ) + @(Get-ChildItem -LiteralPath $temp -Filter 'gitoodo-deliver-*' -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName })
    # The former desktop helper used %LOCALAPPDATA%\Temp, also when TEMP points elsewhere.
    if ($local) { $files += Join-Path (Join-Path $local 'Temp') $GitoodoLcuFolder }
    [pscustomobject]@{
        CloneRoot = Get-Setting $orch 'clone_root' '~/gitoodo/repos'
        WorktreeRoot = Get-Setting $orch 'worktree_root' '~/gitoodo/worktrees'
        Prefix = $(if ($orch -and $orch.dispatch -and $orch.dispatch.branch_prefix) { [string]$orch.dispatch.branch_prefix } else { 'gitoodo' })
        ProjectsFolders = $projects
        LocalPaths = $paths
        InstallDir = $installDir
        Installed = [bool]$installed
        Packages = @(Get-GitoodoPackage)
        StableBins = @(foreach ($id in $GitoodoIdentifiers) { Join-Path (Join-Path $local $id) 'bin' })
        BinDirs = @($binDirs | Sort-Object -Unique)
        Files = @($files | Sort-Object -Unique)
    }
}

# Everything still there, one line each.
function Get-Remains($Ctx) {
    $lines = @()
    if (Test-Path -LiteralPath $GitoodoUninstallKey) { $lines += "  registry  $GitoodoUninstallKey" }
    foreach ($pkg in (Get-GitoodoPackage)) { $lines += "  package   $($pkg.PackageFullName)" }
    foreach ($p in (Get-PackageRemains)) { $lines += "  file      $p" }
    foreach ($p in @($Ctx.InstallDir) + $Ctx.Files + (Get-SkillPaths) + (Get-Shortcuts $Ctx.InstallDir)) {
        if (Test-Present $p) { $lines += "  file      $p" }
    }
    foreach ($k in (Get-ManufacturerKeys $Ctx.InstallDir)) { $lines += "  registry  $($k -replace '^Microsoft.PowerShell.Core\\Registry::HKEY_CURRENT_USER', 'HKCU:')" }
    foreach ($e in (Get-RunEntries)) { $lines += "  autostart $($e.Key)\$($e.Name)" }
    foreach ($p in (Get-PathEntries $Ctx)) { $lines += "  PATH      $p" }
    foreach ($t in (Get-GitoodoTasks)) { $lines += "  task      $t" }
    foreach ($c in (Get-GitoodoCredentials)) { $lines += "  credential $c" }
    foreach ($t in (Get-LcuTasks)) { $lines += "  task      \$t" }
    foreach ($p in (Get-GitoodoProcesses $Ctx)) { $lines += "  process   $($p.Id) $($p.Path)" }
    foreach ($p in (Get-LcuProcesses)) { $lines += "  process   $($p.Id) $($p.ProcessName)" }
    foreach ($p in @($Ctx.CloneRoot, $Ctx.WorktreeRoot)) { if (Test-Present $p) { $lines += "  repos     $p" } }
    $lines
}

function Read-YesNo([string]$Question, [bool]$AssumeYes) {
    if ($AssumeYes) { return $false }
    try { if ([Console]::IsInputRedirected -or -not [Environment]::UserInteractive) { return $false } } catch { return $false }
    try { $answer = Read-Host "gitoodo: $Question [y/N]" } catch { return $false }
    $answer -in @('y', 'Y', 'yes', 'j', 'J', 'ja')
}

# --- Main -------------------------------------------------------------------------------------

function Uninstall-Gitoodo {
    if ([Environment]::OSVersion.Platform -ne 'Win32NT' -and $env:GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY -ne '1') {
        Write-Gitoodo 'this uninstaller is for Windows; on macOS use uninstall.sh'; return 1
    }
    $mode = 'remove'
    if ($DryRun -or (Test-Truthy $env:GITOODO_DRY_RUN)) { $mode = 'dry' }
    if ($Check -or (Test-Truthy $env:GITOODO_CHECK)) { $mode = 'check' }
    $repos = 'ask'
    if ($KeepRepos -or (Test-Truthy $env:GITOODO_KEEP_REPOS)) { $repos = 'keep' }
    if ($RemoveRepos -or (Test-Truthy $env:GITOODO_REMOVE_REPOS)) { $repos = 'purge' }
    $assumeYes = $Yes.IsPresent -or (Test-Truthy $env:GITOODO_YES)
    foreach ($v in @('GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE')) { Remove-Item "Env:\$v" -ErrorAction SilentlyContinue }
    $env:GIT_TERMINAL_PROMPT = '0'; $env:GIT_OPTIONAL_LOCKS = '0'

    $ctx = Get-Context
    $headings = @("removing Gitoodo's worktrees and branches from the working copies:", 'kept these, because removing them would lose work:')

    # Test hook (scripts/uninstall-windows.test.ps1): only the working-copy step, nothing else.
    if ($env:GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY -eq '1') {
        if ($mode -eq 'dry') {
            Show-Cleanup (Invoke-CheckoutCleanup 'dry' (Get-Checkouts $ctx) $ctx) 'would remove from the working copies:' 'would keep there (work not saved):'
        } else {
            Show-Cleanup (Invoke-CheckoutCleanup 'run' (Get-Checkouts $ctx) $ctx) $headings[0] $headings[1]
        }
        return 0
    }

    if ($mode -eq 'check' -or $mode -eq 'dry') {
        $left = @(Get-Remains $ctx)
        $cleanup = @()
        if ($mode -eq 'dry') { $cleanup = @(Invoke-CheckoutCleanup 'dry' (Get-Checkouts $ctx) $ctx) }
        if ($left.Count -eq 0 -and $cleanup.Count -eq 0) { Write-Gitoodo 'nothing of Gitoodo is left on this PC'; return 0 }
        if ($mode -eq 'check') { Write-Gitoodo 'still present:'; $left | ForEach-Object { Write-Host $_ }; return 1 }
        $removable = @($left | Where-Object { -not $_.StartsWith('  repos ') })
        if ($removable.Count) { Write-Gitoodo 'would remove:'; $removable | ForEach-Object { Write-Host $_ } }
        Show-Cleanup $cleanup 'would remove from the working copies (with any repository choice):' 'would keep there (work not saved):'
        $roots = @($left | Where-Object { $_.StartsWith('  repos ') })
        if ($roots.Count) {
            switch ($repos) {
                'keep' { Write-Gitoodo 'would keep the repositories (-KeepRepos):' }
                'purge' { Write-Gitoodo 'would remove the repositories, unless they hold work that is not saved (-RemoveRepos):' }
                default { Write-Gitoodo 'would ask before removing (or follow -RemoveRepos / -KeepRepos):' }
            }
            $roots | ForEach-Object { Write-Host $_ }
            if ($repos -ne 'keep') {
                $unsafe = @(Get-UnsafeWork $ctx)
                if ($unsafe.Count) { Write-Gitoodo 'would keep in any case (work not saved):'; $unsafe | ForEach-Object { Write-Host "  $_" } }
            }
        }
        Show-AssistantsNote
        return 0
    }

    Write-Gitoodo 'stopping Gitoodo'
    Remove-GitoodoTasks
    $procs = Get-GitoodoProcesses $ctx
    if ($procs.Count) { $procs | Stop-Process -Force -ErrorAction SilentlyContinue }
    foreach ($i in 1..20) { if ((Get-GitoodoProcesses $ctx).Count -eq 0) { break }; Start-Sleep -Milliseconds 250 }
    foreach ($t in (Get-LcuTasks)) {
        Stop-ScheduledTask -TaskPath '\' -TaskName $t -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskPath '\' -TaskName $t -Confirm:$false -ErrorAction SilentlyContinue
    }
    Get-LcuProcesses | Stop-Process -Force -ErrorAction SilentlyContinue

    Write-Gitoodo 'removing the stored tokens'
    foreach ($c in (Get-GitoodoCredentials)) { [void][GitoodoCred]::Delete($c) }

    # Read from the settings before they go: which working copies hold Gitoodo's worktrees.
    $knownCheckouts = @(Get-Checkouts $ctx)

    Write-Gitoodo 'removing the app, the command and all Gitoodo data'
    foreach ($pkg in $ctx.Packages) {
        # No uninstall hooks in an MSIX: the tasks and processes are already gone (above).
        try { Remove-AppxPackage -Package $pkg.PackageFullName -ErrorAction Stop }
        catch { Write-Gitoodo "removing the package $($pkg.PackageFullName) failed: $($_.Exception.Message)" }
    }
    $uninstaller = Join-Path $ctx.InstallDir 'uninstall.exe'
    if ($ctx.Installed -and (Test-Path -LiteralPath $uninstaller)) {
        # `_?=` keeps the uninstaller in place, so waiting for it works; the folder goes below.
        $p = Start-Process -FilePath $uninstaller -ArgumentList '/S', "_?=$($ctx.InstallDir)" -Wait -PassThru
        if ($p.ExitCode -ne 0) { Write-Gitoodo "the app's uninstaller reported $($p.ExitCode); removing its files directly" }
    }
    Remove-Item -LiteralPath $GitoodoUninstallKey -Recurse -Force -ErrorAction SilentlyContinue
    foreach ($k in (Get-ManufacturerKeys $ctx.InstallDir)) {
        $parent = Split-Path $k
        Remove-Item -LiteralPath $k -Recurse -Force -ErrorAction SilentlyContinue
        $pi = Get-Item -LiteralPath $parent -ErrorAction SilentlyContinue
        if ($pi -and $pi.SubKeyCount -eq 0 -and $pi.ValueCount -eq 0) { Remove-Item -LiteralPath $parent -Force -ErrorAction SilentlyContinue }
    }
    foreach ($e in (Get-RunEntries)) { Remove-ItemProperty -LiteralPath $e.Key -Name $e.Name -ErrorAction SilentlyContinue }
    Remove-PathEntries $ctx
    foreach ($p in @(Get-Shortcuts $ctx.InstallDir) + @($ctx.InstallDir) + $ctx.Files + @(Get-SkillPaths)) {
        if (Test-Present $p) { Remove-Path $p }
    }

    if ((Get-RepoDirs $ctx).Count -gt 0 -and $repos -eq 'ask') {
        Write-Gitoodo "Gitoodo cloned repositories to $($ctx.CloneRoot) and keeps worker worktrees in $($ctx.WorktreeRoot)."
        if (Read-YesNo 'remove them as well (work that is not saved is always kept)?' $assumeYes) { $repos = 'purge' } else { $repos = 'keep' }
    }
    # With either choice the workers' worktrees and branches leave the working copies (#771).
    Show-Cleanup (Invoke-CheckoutCleanup 'run' $knownCheckouts $ctx) $headings[0] $headings[1]
    $keptRepos = $true
    if ($repos -eq 'purge') {
        $unsafe = @(Get-UnsafeWork $ctx)
        if ($unsafe.Count) {
            Write-Gitoodo 'kept the repositories, because they hold work that is not saved:'
            $unsafe | ForEach-Object { Write-Host "  $_" }
            Write-Gitoodo 'push or remove that work, then run the uninstaller again with -RemoveRepos'
        } else {
            $keptRepos = $false
            foreach ($root in @($ctx.WorktreeRoot, $ctx.CloneRoot)) { if (Test-Present $root) { Remove-Path $root } }
            # The default parent (~\gitoodo) goes too once it is empty.
            $parent = Join-Path (Get-HomeDir) 'gitoodo'
            if ((Test-Path -LiteralPath $parent) -and @(Get-ChildItem -LiteralPath $parent -Force).Count -eq 0) { Remove-Item -LiteralPath $parent -Force }
            # Your own checkouts forget the worktrees that went with the root.
            foreach ($co in $knownCheckouts) { if (Test-Path -LiteralPath $co) { [void](Invoke-Git -C $co worktree prune) } }
        }
    }

    Show-AssistantsNote
    $left = @(Get-Remains $ctx)
    if ($keptRepos) { $left = @($left | Where-Object { -not $_.StartsWith('  repos ') }) }
    if ($left.Count -eq 0) {
        Write-Gitoodo 'Gitoodo is removed; nothing is left on this PC'
        $kept = @(@($ctx.CloneRoot, $ctx.WorktreeRoot) | Where-Object { $_ -and (Test-Present $_) })
        if ($keptRepos -and $kept.Count) { Write-Gitoodo "kept the repositories in $($kept -join ' and ')" }
        return 0
    }
    Write-Gitoodo 'removed, but these are still present:'
    $left | ForEach-Object { Write-Host $_ }
    1
}

$code = 1
try {
    $code = Uninstall-Gitoodo | Select-Object -Last 1
} catch {
    Write-Host "gitoodo: error: $($_.Exception.Message)" -ForegroundColor Red
    if ($env:GITOODO_DEBUG -eq '1') { Write-Host $_.ScriptStackTrace }
}
# `exit` would close the window of `irm | iex`; only a script file run reports a code.
if ($PSCommandPath -and $MyInvocation.InvocationName -ne '.') { exit $code }
