# Test of uninstall.ps1 -KeepRepos and -DryRun (#564, as scripts/uninstall-keep-repos.test.sh for
# macOS): Gitoodo's worktrees and branches leave the working copies when nothing would be lost;
# everything else stays. Runs only the working-copy step (GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY)
# against a temp profile (USERPROFILE, APPDATA, LOCALAPPDATA) with a temp bare origin and temp
# clones, so no real app, setting, token or repository is touched. No Pester needed:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/uninstall-windows.test.ps1
# Also runs under pwsh on macOS/Linux (only this hook is platform-neutral).
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'uninstall.ps1'
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Write-Output 'skip: git missing'; exit 0 }

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("gitoodo-uninstall-test-" + [guid]::NewGuid().ToString('N'))
$tmp = (New-Item -ItemType Directory -Path $tmp).FullName
$home2 = Join-Path $tmp 'home'
$appdata = Join-Path $home2 'AppData\Roaming'
$config = Join-Path $appdata 'de.gitoodo.app'
New-Item -ItemType Directory -Force -Path $config, (Join-Path $home2 'Developer') | Out-Null
$saved = @{}
foreach ($v in 'USERPROFILE', 'HOME', 'APPDATA', 'LOCALAPPDATA', 'GIT_CONFIG_GLOBAL', 'GIT_CONFIG_NOSYSTEM', 'GIT_AUTHOR_NAME',
    'GIT_AUTHOR_EMAIL', 'GIT_COMMITTER_NAME', 'GIT_COMMITTER_EMAIL', 'GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY', 'GITOODO_CONFIG_DIR') {
    $saved[$v] = [Environment]::GetEnvironmentVariable($v)
}
$gitConfig = Join-Path $tmp 'gitconfig'
Set-Content -LiteralPath $gitConfig -Value ''
$env:GIT_CONFIG_GLOBAL = $gitConfig; $env:GIT_CONFIG_NOSYSTEM = '1'
$env:GIT_AUTHOR_NAME = 't'; $env:GIT_AUTHOR_EMAIL = 't@t'; $env:GIT_COMMITTER_NAME = 't'; $env:GIT_COMMITTER_EMAIL = 't@t'
Remove-Item Env:\GITOODO_CONFIG_DIR -ErrorAction SilentlyContinue

$fails = 0
function Check([string]$What, [scriptblock]$Test) {
    $ok = $false
    try { $ok = [bool](& $Test) } catch { $ok = $false }
    if ($ok) { Write-Output "ok    $What" } else { Write-Output "FAIL  $What"; $script:fails++ }
}
function G {
    $ErrorActionPreference = 'Continue'
    & git @args *> $null
    if ($LASTEXITCODE -ne 0) { throw "git $args failed" }
}
function Commit([string]$Dir, [string]$File) {
    Set-Content -LiteralPath (Join-Path $Dir $File) -Value $File
    G -C $Dir add $File; G -C $Dir commit -q -m $File
}
function Has-Branch([string]$Dir, [string]$Branch) {
    $ErrorActionPreference = 'Continue'
    & git -C $Dir show-ref --verify --quiet "refs/heads/$Branch" *> $null
    $LASTEXITCODE -eq 0
}
$hostExe = (Get-Process -Id $PID).Path
function Run([string[]]$Arguments, [string]$Profile = $home2) {
    $env:USERPROFILE = $Profile; $env:HOME = $Profile; $env:APPDATA = (Join-Path $Profile 'AppData\Roaming')
    $env:LOCALAPPDATA = (Join-Path $Profile 'AppData\Local')
    $env:GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY = '1'
    try {
        $ErrorActionPreference = 'Continue'
        $out = & $hostExe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $script @Arguments 2>&1 6>&1
        ($out | ForEach-Object { [string]$_ }) -join "`n"
    } finally {
        foreach ($v in 'USERPROFILE', 'HOME', 'APPDATA', 'LOCALAPPDATA', 'GITOODO_UNINSTALL_TEST_CHECKOUTS_ONLY') {
            [Environment]::SetEnvironmentVariable($v, $saved[$v])
        }
    }
}

try {
    # Origin with one commit, three working copies of it.
    $origin = Join-Path $tmp 'origin.git'
    G init -q --bare -b main $origin
    $seed = Join-Path $tmp 'seed'
    G init -q -b main $seed
    Commit $seed 'base'
    G -C $seed remote add origin $origin
    G -C $seed push -q origin main
    $clone = Join-Path $home2 'gitoodo\repos\acme\app'   # in the default clone root
    $projects = Join-Path $home2 'Developer\app2'        # found in a projects folder
    $own = Join-Path $tmp 'own\app3'                     # a repository's own local path
    foreach ($dir in $clone, $projects, $own) { G clone -q $origin $dir }
    $orch = @{
        dispatch = @{ projects_folders = @('~/Developer') }
        repos = @(@{ account_id = 'a'; full_name = 'acme/app3'; local_path = $own }, @{ account_id = 'a'; full_name = 'acme/x' })
    }
    [IO.File]::WriteAllText((Join-Path $config 'orchestration.json'), ($orch | ConvertTo-Json -Depth 5))
    $root = Join-Path $home2 'gitoodo\worktrees'

    # Clone: clean and pushed (removed), dirty (kept), unpushed commit (kept).
    G -C $clone worktree add -q -b gitoodo/1-clean (Join-Path $root 'app\1')
    Commit (Join-Path $root 'app\1') 'one'
    G -C (Join-Path $root 'app\1') push -q origin gitoodo/1-clean
    G -C $clone worktree add -q -b gitoodo/2-dirty (Join-Path $root 'app\2')
    Set-Content -LiteralPath (Join-Path $root 'app\2\wip.txt') -Value 'wip'
    G -C $clone worktree add -q -b gitoodo/3 (Join-Path $root 'app\3')
    Commit (Join-Path $root 'app\3') 'three'
    # Projects-folder copy: clean issue worktree (removed), a marked worktree elsewhere (removed), an
    # agent session (stays), the user's own worktree on an issue-like branch (stays).
    G -C $projects worktree add -q -b gitoodo/4-x (Join-Path $root 'app2\4')
    G -C $projects worktree add -q -b gitoodo/5-m (Join-Path $tmp 'elsewhere\5')
    Set-Content -LiteralPath (Join-Path $projects '.git\worktrees\5\gitoodo-owner') -Value '{"issue":"a/acme/app2#5","branch":"gitoodo/5-m","created_at":0}'
    G -C $projects worktree add -q -b agent-session/1 (Join-Path $root 'app2\session-1')
    G -C $projects worktree add -q -b gitoodo/6-user (Join-Path $tmp 'userwt')
    # A worktree whose folder is already gone: its entry is pruned, its (saved) branch deleted.
    G -C $projects worktree add -q -b gitoodo/11-gone (Join-Path $root 'app2\11')
    Remove-Item -Recurse -Force (Join-Path $root 'app2\11')
    # Own path: branches only, plus the user's stash and changes.
    G -C $own branch gitoodo/7-done
    G -C $own checkout -q -b gitoodo/8-local
    Commit $own 'eight'
    G -C $own checkout -q main
    G -C $own branch feature/x
    G -C $own branch gitoodo-backup/9
    G -C $own branch gitoodo/x-10
    Set-Content -LiteralPath (Join-Path $own 'base') -Value 'stash'; G -C $own stash push -q -m keep-me
    Set-Content -LiteralPath (Join-Path $own 'base') -Value 'change'

    function State {
        $ErrorActionPreference = 'Continue'
        $s = foreach ($dir in $clone, $projects, $own) {
            & git -C $dir worktree list --porcelain; & git -C $dir for-each-ref; & git -C $dir stash list
        }
        $s += Get-ChildItem -Recurse -Force -LiteralPath $root | ForEach-Object { $_.FullName } | Sort-Object
        $s -join "`n"
    }
    $before = State

    # An install the app has not moved from the former identifier yet (#595): its settings are
    # read where they are, so the projects folder is still searched.
    $legacy = Join-Path $appdata 'online.lindstedt.gitoodo'
    Move-Item -LiteralPath $config -Destination $legacy
    $legacyDry = Run @('-DryRun', '-KeepRepos')
    Move-Item -LiteralPath $legacy -Destination $config
    Check "former identifier's settings are read" { $legacyDry.Contains("worktree  $(Join-Path $root 'app2\4') (gitoodo/4-x)") }
    Check 'dry run with them changes nothing' { $before -eq (State) }

    $dry = Run @('-DryRun', '-KeepRepos')
    Write-Output $dry
    $wt1 = Join-Path $root 'app\1'
    Check 'dry run changes nothing' { $before -eq (State) }
    Check 'dry run names the clean worktree' { $dry.Contains("worktree  $wt1 (gitoodo/1-clean)") }
    Check 'dry run names its branch' { $dry.Contains("branch    gitoodo/1-clean in $clone") }
    Check 'dry run names the done branch' { $dry.Contains("branch    gitoodo/7-done in $own") }
    Check 'dry run keeps the dirty one' { $dry.Contains("$(Join-Path $root 'app\2') (gitoodo/2-dirty): uncommitted changes") }
    Check 'dry run keeps the unpushed one' { $dry.Contains("$(Join-Path $root 'app\3') (gitoodo/3): 1 commits not on origin") }
    Check 'dry run names the stale entry' { $dry.Contains('(folder already gone)') }

    $out = Run @('-KeepRepos')
    Write-Output $out
    Check 'clean worktree removed' { -not (Test-Path $wt1) }
    Check 'its branch deleted' { -not (Has-Branch $clone 'gitoodo/1-clean') }
    Check 'dirty worktree kept' { Test-Path (Join-Path $root 'app\2\wip.txt') }
    Check 'unpushed worktree kept' { Test-Path (Join-Path $root 'app\3') }
    Check 'unpushed branch kept' { Has-Branch $clone 'gitoodo/3' }
    Check 'clean issue worktree in the projects copy removed' { -not (Test-Path (Join-Path $root 'app2\4')) }
    Check 'marked worktree outside the root removed' { -not (Test-Path (Join-Path $tmp 'elsewhere\5')) }
    Check 'agent session kept' { Test-Path (Join-Path $root 'app2\session-1') }
    Check 'agent session branch kept' { Has-Branch $projects 'agent-session/1' }
    Check "the user's own worktree kept" { Test-Path (Join-Path $tmp 'userwt') }
    Check 'its branch kept' { Has-Branch $projects 'gitoodo/6-user' }
    Check 'pushed issue branch deleted' { -not (Has-Branch $own 'gitoodo/7-done') }
    Check 'unpushed issue branch kept' { Has-Branch $own 'gitoodo/8-local' }
    foreach ($b in 'feature/x', 'gitoodo-backup/9', 'gitoodo/x-10') { Check "user branch $b kept" { Has-Branch $own $b } }
    Check 'stash kept' { (& git -C $own stash list) -match 'keep-me' }
    Check 'working-tree change kept' { (Get-Content (Join-Path $own 'base')) -match 'change' }
    Check 'clones kept' { Test-Path (Join-Path $clone '.git') }
    Check 'stale entry pruned' { -not ((& git -C $projects worktree list) -match 'app2/11') }
    Check 'its branch deleted' { -not (Has-Branch $projects 'gitoodo/11-gone') }
    Check 'output lists what was kept' { $out.Contains('1 commits not on origin') }

    # Nothing to clean (no settings, no working copies): no error.
    $empty = Join-Path $tmp 'empty'
    New-Item -ItemType Directory -Force -Path $empty | Out-Null
    $none = Run @('-KeepRepos') $empty
    Check 'nothing to clean: no error' { -not $none.Contains('error') }
} finally {
    foreach ($v in $saved.Keys) { [Environment]::SetEnvironmentVariable($v, $saved[$v]) }
    # git marks pack files read-only; clear that so the temp tree can go.
    Get-ChildItem -Recurse -Force -LiteralPath $tmp -File -ErrorAction SilentlyContinue | ForEach-Object { $_.IsReadOnly = $false }
    Remove-Item -Recurse -Force -LiteralPath $tmp -ErrorAction SilentlyContinue
}

if ($fails -ne 0) { Write-Output "$fails check(s) failed"; exit 1 }
Write-Output 'uninstall.ps1 -KeepRepos: all checks passed'

exit 0
