//! Builds this build's source state on a worker machine of another system (#1465): a dev build
//! has no published release, so a machine on another system cannot get a copy of it. When this
//! build still knows its source (`build_id::git_dir` holds `build_id::commit`) and the machine
//! has a Rust toolchain, the source of exactly that commit goes there as an archive, is built
//! there and installed like a copy (`activate_command`); the service takes it up when it is idle.
//!
//! Only what the CLI needs is sent (the workspace manifests and the crates), never the working
//! tree, a token or anything outside the commit. The build stays in `~/.cache/gitoodo-build`
//! there, so the next update compiles only what changed. One build at a time uses that folder
//! (a lock with a heartbeat, taken over when its build was left behind): a second computer
//! waits for the first instead of unpacking over its build. A machine without a toolchain gets
//! [`HostErrorKind::NoToolchain`]; a build that fails names its last lines
//! ([`HostErrorKind::BuildFailed`]).

use std::path::{Path, PathBuf};

use crate::orchestration::dispatch::satellite::{Link, activate_command, ssh_exec_args};
use crate::remote_machine::{RemoteShell, ps_literal};
use crate::satellite_host::{HostError, HostErrorKind, HostState, Tools, step, take_over};

/// The archive's place on the machine, below the home folder (scp and ssh start there).
pub const REMOTE_ARCHIVE: &str = ".cache/gitoodo-build/src.tar.gz";

/// What of the commit is always sent: the workspace manifest and its lock file. The folders of the
/// workspace's members come with them ([`source_paths`]), since `cargo build -p gitoodo-cli` reads
/// every member's manifest. Entries missing from the commit are left out.
const SOURCE_PATHS: [&str; 2] = ["Cargo.toml", "Cargo.lock"];

/// The top-level paths a build needs, from the commit's workspace manifest: [`SOURCE_PATHS`] and
/// the first folder of every member (`crates/*` sends `crates`). A member added later (as
/// `src-mobile` was) comes along without a change here.
fn source_paths(manifest: &str) -> Vec<String> {
    let mut paths: Vec<String> = SOURCE_PATHS.iter().map(|p| (*p).to_owned()).collect();
    let members = toml::from_str::<toml::Value>(manifest)
        .ok()
        .and_then(|v| v.get("workspace")?.get("members")?.as_array().cloned())
        .unwrap_or_default();
    for member in members.iter().filter_map(toml::Value::as_str) {
        let Some(top) = member
            .split('/')
            .find(|part| !part.is_empty() && *part != ".")
        else {
            continue;
        };
        if !paths.iter().any(|p| p == top) {
            paths.push(top.to_owned());
        }
    }
    paths
}

/// The Cargo profile of a build there (`[profile.satellite]` in the workspace manifest, #1927):
/// release code without fat LTO, so an update compiles in minutes.
pub const PROFILE: &str = "satellite";

/// Lines of a failed build kept for the message.
const LOG_LINES: usize = 15;

/// Largest part of a failed build's output kept for the message.
const MAX_LOG_CHARS: usize = 1500;

/// A full or abbreviated commit hash, nothing else: it goes into a shell command.
fn valid_commit(commit: &str) -> bool {
    (7..=64).contains(&commit.len()) && commit.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The file there that names the commit last built and installed ([`installed_command`]).
const INSTALLED_MARK: &str = "installed-commit";

/// Creates the build folder and says whether `cargo` is there (on PATH or in `~/.cargo/bin`,
/// which non-interactive ssh sessions often miss): prints `toolchain=yes` or `toolchain=no`,
/// and `installed=<commit>` when a build of that commit is installed already.
#[must_use]
pub fn toolchain_command(shell: RemoteShell) -> String {
    shell.command(
        &format!(
            "mkdir -p .cache/gitoodo-build && if command -v cargo >/dev/null 2>&1 || [ -x \"$HOME/.cargo/bin/cargo\" ]; then echo toolchain=yes; else echo toolchain=no; fi; \
[ -f .cache/gitoodo-build/{INSTALLED_MARK} ] && printf 'installed=%s\\n' \"$(cat .cache/gitoodo-build/{INSTALLED_MARK})\"; exit 0"
        ),
        &format!(
            "$ErrorActionPreference='Stop'; $d=Join-Path $HOME '.cache\\gitoodo-build'; New-Item -ItemType Directory -Force -Path $d | Out-Null; \
$c=Get-Command cargo -ErrorAction SilentlyContinue; if(-not $c -and (Test-Path -LiteralPath (Join-Path $HOME '.cargo\\bin\\cargo.exe'))){{$c=1}}; \
if($c){{'toolchain=yes'}}else{{'toolchain=no'}}; $m=Join-Path $d '{INSTALLED_MARK}'; \
if(Test-Path -LiteralPath $m){{'installed=' + (Get-Content -LiteralPath $m -Raw).Trim()}}"
        ),
    )
}

/// What [`toolchain_command`] found (pure).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// `None` when it printed no answer.
    pub toolchain: Option<bool>,
    /// The commit whose build is installed there already.
    pub installed: Option<String>,
}

/// Reads [`toolchain_command`]'s output (pure).
#[must_use]
pub fn parse_found(output: &str) -> Found {
    let mut found = Found::default();
    for line in output.lines().map(str::trim) {
        match line {
            "toolchain=yes" => found.toolchain = Some(true),
            "toolchain=no" => found.toolchain = Some(false),
            _ => {
                if let Some(commit) = line.strip_prefix("installed=").filter(|c| valid_commit(c)) {
                    found.installed = Some(commit.to_ascii_lowercase());
                }
            }
        }
    }
    found
}

/// Notes that the build of `commit` is installed (after `activate_command`): the next update
/// of the same commit only lets the service take it up, nothing is sent or built again.
#[must_use]
pub fn installed_command(shell: RemoteShell, commit: &str) -> String {
    shell.command(
        &format!("printf '%s\\n' {commit} > .cache/gitoodo-build/{INSTALLED_MARK}"),
        &format!(
            "Set-Content -LiteralPath (Join-Path $HOME '.cache\\gitoodo-build\\{INSTALLED_MARK}') -Value {}",
            ps_literal(commit)
        ),
    )
}

/// The build folder's lock there: a folder made with one atomic `mkdir`, holding the `owner`
/// (the token of the build that holds it) and its `beat` (`<unix seconds> <steps>`). One build
/// at a time uses the folder, whichever computer started it; a second one waits for it.
pub(crate) const LOCK: &str = "lock";

/// A lock whose build gave no beat for this long was left behind (the build crashed, was killed
/// or lost its connection) and is taken over.
pub const STALE_SECS: i64 = 5 * 60;

/// Seconds between two beats of a running build there.
const BEAT_SECS: u64 = 5;

/// A beat at most this old shows that the build there still runs.
pub const FRESH_SECS: i64 = 90;

/// Seconds between two looks at a running build, or at the build that holds the folder.
const POLL_SECS: u64 = 30;

/// The longest a build there may take, the wait for the folder included.
pub const BUILD_MAX_SECS: u64 = 2 * 60 * 60;

/// How a build there goes on (#1466): reported while it runs, so the update is shown as under
/// way and the restarts that wait for it keep waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildProgress {
    /// This build runs there; `steps` crates are compiled so far.
    Building { steps: u32 },
    /// Another build holds the folder there and still runs; this one waits for it.
    Waiting { steps: u32 },
}

/// A lock token: letters and digits only, it goes into a shell command.
fn valid_token(token: &str) -> bool {
    (8..=64).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// A token of this attempt, unique across processes and computers in practice.
fn new_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{:x}{nanos:x}", std::process::id())
}

/// Takes the build folder's lock for `token`: prints `lock=ok`, or `lock=busy <steps> <age>`
/// while another build holds it (`age` seconds since its last beat). A lock without a beat for
/// [`STALE_SECS`] is taken over (`lock=stale` before `lock=ok`). `token` must be checked.
#[must_use]
pub fn lock_command(shell: RemoteShell, token: &str) -> String {
    let minutes = STALE_SECS / 60;
    shell.command(
        &format!(
            "d=\"$HOME/.cache/gitoodo-build\"; mkdir -p \"$d\" && cd \"$d\" || exit 1; now=$(date +%s); \
if [ -d {LOCK} ]; then b=$(cut -d' ' -f1 {LOCK}/beat 2>/dev/null); \
case \"$b\" in ''|*[!0-9]*) if [ -n \"$(find {LOCK} -maxdepth 0 -mmin +{minutes} 2>/dev/null)\" ]; then b=0; else b=$now; fi;; esac; \
if [ $((now - b)) -gt {STALE_SECS} ] && mv {LOCK} {LOCK}.stale-{token} 2>/dev/null; then rm -rf {LOCK}.stale-{token}; echo lock=stale; fi; fi; \
if mkdir {LOCK} 2>/dev/null; then printf '%s\\n' {token} > {LOCK}/owner; printf '%s 0\\n' \"$now\" > {LOCK}/beat; echo lock=ok; \
else b=$(cut -d' ' -f1 {LOCK}/beat 2>/dev/null); s=$(cut -d' ' -f2 {LOCK}/beat 2>/dev/null); \
case \"$b\" in ''|*[!0-9]*) b=$now;; esac; printf 'lock=busy %s %s\\n' \"${{s:-0}}\" $((now - b)); fi"
        ),
        &format!(
            "$ErrorActionPreference='Stop'; $d=Join-Path $HOME '.cache\\gitoodo-build'; New-Item -ItemType Directory -Force -Path $d | Out-Null; \
Set-Location -LiteralPath $d; $now=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds(); \
function Beat($i){{ try{{ ((Get-Content -LiteralPath '{LOCK}\\beat' -Raw).Trim() -split ' ')[$i] }} catch {{ $null }} }}; \
if(Test-Path -LiteralPath '{LOCK}'){{ $b=Beat 0; if($b -notmatch '^[0-9]+$'){{ if((Get-Item -LiteralPath '{LOCK}').LastWriteTimeUtc -lt [DateTime]::UtcNow.AddSeconds(-{STALE_SECS})){{$b=0}}else{{$b=$now}} }}; \
if($now-[int64]$b -gt {STALE_SECS}){{ try{{ Rename-Item -LiteralPath '{LOCK}' -NewName '{LOCK}.stale-{token}'; Remove-Item -Recurse -Force -LiteralPath '{LOCK}.stale-{token}'; 'lock=stale' }} catch {{}} }} }}; \
$ok=$true; try{{ New-Item -ItemType Directory -Path '{LOCK}' | Out-Null }} catch {{ $ok=$false }}; \
if($ok){{ Set-Content -LiteralPath '{LOCK}\\owner' -Value '{token}'; Set-Content -LiteralPath '{LOCK}\\beat' -Value \"$now 0\"; 'lock=ok' }} \
else {{ $b=Beat 0; if($b -notmatch '^[0-9]+$'){{$b=$now}}; $s=Beat 1; if($s -notmatch '^[0-9]+$'){{$s='0'}}; 'lock=busy ' + $s + ' ' + ($now-[int64]$b) }}"
        ),
    )
}

/// Gives the build folder's lock back, only while `token` holds it. `token` must be checked.
#[must_use]
pub fn release_command(shell: RemoteShell, token: &str) -> String {
    shell.command(
        &format!(
            "cd \"$HOME/.cache/gitoodo-build\" 2>/dev/null || exit 0; [ \"$(cat {LOCK}/owner 2>/dev/null)\" = {token} ] && rm -rf {LOCK}; exit 0"
        ),
        &format!(
            "$l=Join-Path $HOME '.cache\\gitoodo-build\\{LOCK}'; $o=Join-Path $l 'owner'; \
if((Test-Path -LiteralPath $o) -and ((Get-Content -LiteralPath $o -Raw).Trim() -eq '{token}')){{ Remove-Item -Recurse -Force -LiteralPath $l }}"
        ),
    )
}

/// Prints the lock's state there: `now=<unix seconds>`, and `beat=<unix seconds> <steps>` and
/// `owner=<token>` while one holds it ([`parse_beat`]).
#[must_use]
pub fn progress_command(shell: RemoteShell) -> String {
    shell.command(
        &format!(
            "l=\"$HOME/.cache/gitoodo-build/{LOCK}\"; printf 'now=%s\\n' \"$(date +%s)\"; \
[ -f \"$l/beat\" ] && printf 'beat=%s\\n' \"$(cat \"$l/beat\")\"; [ -f \"$l/owner\" ] && printf 'owner=%s\\n' \"$(cat \"$l/owner\")\"; exit 0"
        ),
        &format!(
            "$l=Join-Path $HOME '.cache\\gitoodo-build\\{LOCK}'; 'now=' + [DateTimeOffset]::UtcNow.ToUnixTimeSeconds(); \
$b=Join-Path $l 'beat'; if(Test-Path -LiteralPath $b){{ 'beat=' + (Get-Content -LiteralPath $b -Raw).Trim() }}; \
$o=Join-Path $l 'owner'; if(Test-Path -LiteralPath $o){{ 'owner=' + (Get-Content -LiteralPath $o -Raw).Trim() }}"
        ),
    )
}

/// What [`lock_command`] answered (pure).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    /// This build holds the folder now.
    Held,
    /// Another build holds it: its compiled crates and seconds since its last beat.
    Busy { steps: u32, age: i64 },
}

/// Reads [`lock_command`]'s output (pure); `None` when it printed no answer.
#[must_use]
pub fn parse_lock(output: &str) -> Option<Lock> {
    output.lines().map(str::trim).find_map(|line| {
        if line == "lock=ok" {
            return Some(Lock::Held);
        }
        let mut parts = line.strip_prefix("lock=busy")?.split_whitespace();
        let steps = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let age = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        Some(Lock::Busy { steps, age })
    })
}

/// The beat of the build that holds the folder there (pure, [`progress_command`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beat {
    /// Seconds since the beat (the machine's own clock on both ends).
    pub age: i64,
    pub steps: u32,
    pub owner: String,
}

/// Reads [`progress_command`]'s output (pure); `None` while no build holds the folder.
#[must_use]
pub fn parse_beat(output: &str) -> Option<Beat> {
    let (mut now, mut beat, mut owner) = (None, None, None);
    for line in output.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("now=") {
            now = v.parse::<i64>().ok();
        } else if let Some(v) = line.strip_prefix("beat=") {
            let mut parts = v.split_whitespace();
            let at = parts.next().and_then(|s| s.parse::<i64>().ok());
            let steps = parts
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            beat = at.map(|at| (at, steps));
        } else if let Some(v) = line.strip_prefix("owner=") {
            owner = Some(v.to_owned());
        }
    }
    let (at, steps) = beat?;
    Some(Beat {
        age: now? - at,
        steps,
        owner: owner?,
    })
}

/// PowerShell: `Stop-Foreign` ends the builds that still work in the build folder without its
/// lock (an earlier Gitoodo without one, or a build whose connection was cut: Windows keeps it
/// running and its open files keep the folder from being unpacked again). Only run while this
/// build holds the lock, so whatever works there is no one's any more. A process counts when its
/// program or command line names the folder (rustc, build scripts) or it is the `cmd` that runs
/// such a build; its tree is ended from the topmost `cmd`, `cargo` or `rustc` above it. Returns
/// how many trees were ended. Where the account may not read the process list over WMI (an SSH
/// login without administrator rights on some Windows installs answers "access denied"), it ends
/// the processes whose program lies in the folder, which `Get-Process` still shows.
const STOP_FOREIGN: &str = "function Stop-Foreign { $all=$null; try{ $all=@(Get-CimInstance Win32_Process -ErrorAction Stop) } catch {}; \
if($null -eq $all){ $n=0; foreach($p in @(Get-Process -ErrorAction SilentlyContinue)){ $x=$null; try{ $x=$p.Path } catch {}; \
if($p.Id -ne $PID -and $x -and $x.StartsWith($d,[StringComparison]::OrdinalIgnoreCase)){ taskkill /T /F /PID $p.Id 2>&1 | Out-Null; $n++ } }; return $n }; $byId=@{}; foreach($q in $all){ $byId[[int]$q.ProcessId]=$q }; $roots=@{}; \
foreach($q in $all){ if([int]$q.ProcessId -eq $PID -or $q.Name -eq 'powershell.exe'){continue}; \
$hit=($q.ExecutablePath -and $q.ExecutablePath.StartsWith($d,[StringComparison]::OrdinalIgnoreCase)) -or ($q.CommandLine -and $q.CommandLine.IndexOf($d,[StringComparison]::OrdinalIgnoreCase) -ge 0) -or ($q.Name -eq 'cmd.exe' -and $q.CommandLine -like '*-p gitoodo-cli > ..\\build.log*'); \
if(-not $hit){continue}; $top=$q; while($true){ $up=$byId[[int]$top.ParentProcessId]; if($up -and $up.Name -in 'cmd.exe','cargo.exe','rustc.exe' -and [int]$up.ProcessId -ne $PID){$top=$up}else{break} }; $roots[[int]$top.ProcessId]=1 }; \
foreach($r in @($roots.Keys)){ taskkill /T /F /PID $r 2>&1 | Out-Null }; $roots.Count }";

/// What a build log shows when linking failed (an extended regular expression that `grep -E` and
/// PowerShell read alike). An incremental build cut off midway can leave objects that no longer
/// link (`LNK2019` on an `anon.` symbol): such a build cleans the profile and builds once more.
const LINK_ERRORS: &str = "error: linking with|LNK[0-9]{4}|undefined reference to|undefined symbol";

/// Unpacks [`REMOTE_ARCHIVE`], builds the CLI with `commit` embedded (the archive has no Git
/// metadata, `crates/core/build.rs`) and leaves it as the upload `activate_command` installs.
/// Runs only while `token` holds the folder's lock ([`lock_command`]): it beats every
/// [`BEAT_SECS`] with the crates compiled so far, and stops when another build took the lock
/// over. A build that fails to link ([`LINK_ERRORS`]) cleans the profile, says `relinked=1` and
/// builds once more. A failed build prints its last lines to stderr. `commit` and `token` must be checked.
#[must_use]
pub fn build_command(shell: RemoteShell, commit: &str, token: &str) -> String {
    shell.command(
        &format!(
            "set -e; d=\"$HOME/.cache/gitoodo-build\"; cd \"$d\"; own() {{ [ \"$(cat \"$d/{LOCK}/owner\" 2>/dev/null)\" = {token} ]; }}; \
own || {{ echo 'another build holds the build folder' >&2; exit 1; }}; \
rm -rf src; mkdir src; tar -xzf src.tar.gz -C src; rm -f src.tar.gz; PATH=\"$HOME/.cargo/bin:$PATH\"; export PATH; cd src; \
GITOODO_COMMIT={commit}; CARGO_TARGET_DIR=\"$d/target\"; export GITOODO_COMMIT CARGO_TARGET_DIR; \
b() {{ cargo build --profile {PROFILE} --locked -p gitoodo-cli >\"$d/build.log\" 2>&1 & p=$!; \
while kill -0 $p 2>/dev/null; do if ! own; then kill $p 2>/dev/null || true; echo 'another build took over the build folder' >&2; exit 1; fi; \
printf '%s %s\\n' \"$(date +%s)\" \"$(grep -c '^ *Compiling' \"$d/build.log\" || true)\" > \"$d/{LOCK}/beat\" 2>/dev/null || true; sleep {BEAT_SECS}; done; wait $p; }}; \
if ! b; then if grep -Eq '{LINK_ERRORS}' \"$d/build.log\"; then echo relinked=1; cargo clean --profile {PROFILE} >/dev/null 2>&1 || rm -rf \"$d/target/{PROFILE}\"; \
if ! b; then tail -n {LOG_LINES} \"$d/build.log\" >&2; exit 1; fi; else tail -n {LOG_LINES} \"$d/build.log\" >&2; exit 1; fi; fi; \
mkdir -p \"$HOME/.local/bin\"; cp \"$d/target/{PROFILE}/gitoodo\" \"$HOME/.local/bin/gitoodo.upload\"; echo built=ok"
        ),
        &format!(
            "$ErrorActionPreference='Stop'; $d=Join-Path $HOME '.cache\\gitoodo-build'; Set-Location -LiteralPath $d; \
$own=Join-Path $d '{LOCK}\\owner'; $beat=Join-Path $d '{LOCK}\\beat'; $log=Join-Path $d 'build.log'; \
function Own {{ (Test-Path -LiteralPath $own) -and ((Get-Content -LiteralPath $own -Raw).Trim() -eq '{token}') }}; \
if(-not (Own)){{ [Console]::Error.WriteLine('another build holds the build folder'); exit 1 }}; \
{FOREIGN}; $ended=0; for($i=0; $i -lt 5; $i++){{ $n=Stop-Foreign; if($n -eq 0){{break}}; $ended+=$n; Start-Sleep -Seconds 2 }}; if($ended){{'foreign=' + $ended}}; \
for($i=0;; $i++){{ try{{ if(Test-Path -LiteralPath src){{Remove-Item -Recurse -Force -LiteralPath src}}; break }} catch {{ if($i -ge 5){{throw}}; Start-Sleep -Seconds 3; $null=Stop-Foreign }} }}; \
New-Item -ItemType Directory -Path src | Out-Null; \
tar -xzf src.tar.gz -C src; if($LASTEXITCODE){{throw 'the source archive could not be unpacked'}}; Remove-Item -Force -LiteralPath src.tar.gz; \
$env:Path=(Join-Path $HOME '.cargo\\bin')+';'+$env:Path; $env:GITOODO_COMMIT={c}; $env:CARGO_TARGET_DIR=(Join-Path $d 'target'); \
Set-Location -LiteralPath src; \
function Build {{ $p=Start-Process -FilePath cmd.exe -ArgumentList '/c','cargo build --profile {PROFILE} --locked -p gitoodo-cli > ..\\build.log 2>&1' -NoNewWindow -PassThru; $null=$p.Handle; \
while(-not $p.WaitForExit({beat_ms})){{ if(-not (Own)){{ taskkill /T /F /PID $p.Id 2>&1 | Out-Null; [Console]::Error.WriteLine('another build took over the build folder'); exit 1 }}; \
$n=0; try{{ $n=@(Select-String -LiteralPath $log -Pattern '^\\s*Compiling').Count }} catch {{}}; \
try{{ Set-Content -LiteralPath $beat -Value ('{{0}} {{1}}' -f [DateTimeOffset]::UtcNow.ToUnixTimeSeconds(),$n) }} catch {{}} }}; $p.ExitCode }}; \
function Fail {{ [Console]::Error.WriteLine(((Get-Content -LiteralPath $log -Tail {LOG_LINES}) -join [Environment]::NewLine)); exit 1 }}; \
if(Build){{ if(-not (Select-String -LiteralPath $log -Pattern '{LINK_ERRORS}' -Quiet)){{Fail}}; 'relinked=1'; \
& cmd.exe /c 'cargo clean --profile {PROFILE} >nul 2>&1'; if($LASTEXITCODE){{ Remove-Item -Recurse -Force -LiteralPath (Join-Path $d 'target\\{PROFILE}') -ErrorAction SilentlyContinue }}; \
if(Build){{Fail}} }}; \
New-Item -ItemType Directory -Force -Path (Join-Path $HOME '.local\\bin') | Out-Null; \
Copy-Item -Force -LiteralPath (Join-Path $d 'target\\{PROFILE}\\gitoodo.exe') -Destination (Join-Path $HOME '.local\\bin\\gitoodo.exe.upload'); 'built=ok'",
            c = ps_literal(commit),
            beat_ms = BEAT_SECS * 1000,
            FOREIGN = STOP_FOREIGN,
            LINK_ERRORS = LINK_ERRORS,
        ),
    )
}

/// The end of a failed build's message (pure): its last lines, at most [`MAX_LOG_CHARS`].
#[must_use]
pub fn build_tail(message: &str) -> String {
    let lines: Vec<&str> = message
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    let start = tail
        .char_indices()
        .rev()
        .nth(MAX_LOG_CHARS - 1)
        .map_or(0, |(i, _)| i);
    tail[start..].to_owned()
}

/// The source of `commit` in `git_dir`, if it is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub git_dir: PathBuf,
    pub commit: String,
}

impl Source {
    /// This build's source ([`crate::build_id::commit`] in [`crate::build_id::git_dir`]), when the
    /// folder still has the commit.
    pub async fn of_this_build() -> Option<Self> {
        let source = Self {
            git_dir: crate::build_id::git_dir()?,
            commit: crate::build_id::commit()?.to_owned(),
        };
        source.exists().await.then_some(source)
    }

    async fn git(&self, args: &[&str]) -> Option<String> {
        let out = tokio::process::Command::new("git")
            .arg("--git-dir")
            .arg(&self.git_dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .await
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    async fn exists(&self) -> bool {
        valid_commit(&self.commit)
            && self
                .git(&["cat-file", "-e", &format!("{}^{{commit}}", self.commit)])
                .await
                .is_some()
    }

    /// Writes the archive of the commit's [`source_paths`] to `file`.
    async fn archive(&self, file: &Path) -> Result<(), HostError> {
        let unavailable = || {
            HostError::new(
                HostErrorKind::NoSource,
                format!(
                    "the source of this build ({}) is no longer available here",
                    crate::build_id::short(&self.commit)
                ),
            )
        };
        let listed = self
            .git(&["ls-tree", "--name-only", &self.commit])
            .await
            .ok_or_else(unavailable)?;
        let manifest = self
            .git(&["show", &format!("{}:Cargo.toml", self.commit)])
            .await
            .unwrap_or_default();
        let paths: Vec<String> = source_paths(&manifest)
            .into_iter()
            .filter(|p| listed.lines().any(|l| l == p))
            .collect();
        let out = file.display().to_string();
        let mut args = vec!["archive", "--format=tar.gz", "-o", &out, &self.commit, "--"];
        args.extend(paths.iter().map(String::as_str));
        self.git(&args).await.map(|_| ()).ok_or_else(unavailable)
    }
}

/// Removes the local archive when the build ends.
struct TempArchive(PathBuf);

impl Drop for TempArchive {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Runs commands on the machine.
struct Remote<'a> {
    tools: &'a Tools,
    link: &'a Link,
    env: Vec<(String, String)>,
}

impl Remote<'_> {
    async fn run(&self, command: &str, kind: HostErrorKind) -> Result<String, HostError> {
        step(
            &self.tools.ssh,
            &ssh_exec_args(self.link, command),
            &self.env,
            kind,
        )
        .await
    }

    /// Whether the build of `commit` is installed there already.
    async fn installed(&self, commit: &str) -> Result<bool, HostError> {
        let found = parse_found(
            &self
                .run(
                    &toolchain_command(self.link.shell),
                    HostErrorKind::Unreachable,
                )
                .await?,
        );
        Ok(found.installed.as_deref() == Some(commit))
    }
}

/// What waiting for the build folder ended with.
enum Folder {
    Held,
    /// Another build installed this commit meanwhile: nothing left to build.
    Installed,
}

/// Builds `source` on the machine and installs it there; the service takes it up when idle.
/// One build at a time uses the build folder there ([`lock_command`]): another one (of another
/// computer) is waited for calmly, and when it installed this very build nothing is built
/// again. `on_progress` hears how the build goes on. Returns the machine's state after a
/// handshake (see `satellite_host::take_over`).
///
/// # Errors
/// [`HostErrorKind::NoToolchain`] without `cargo` there, [`HostErrorKind::BuildFailed`] when the
/// build fails (with its last lines) or took longer than [`BUILD_MAX_SECS`],
/// [`HostErrorKind::NoSource`] when the commit cannot be archived here, or the failed transfer
/// step.
pub async fn build_and_install(
    tools: &Tools,
    link: &Link,
    source: &Source,
    on_progress: &(dyn Fn(BuildProgress) + Send + Sync),
) -> Result<HostState, HostError> {
    use HostErrorKind as K;
    if !valid_commit(&source.commit) {
        return Err(HostError::new(K::NoSource, "this build names no commit"));
    }
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let remote = Remote {
        tools,
        link,
        env: link.env(),
    };
    let found = parse_found(
        &remote
            .run(&toolchain_command(link.shell), K::Unreachable)
            .await?,
    );
    // Built and installed before (a service that has not taken it up yet): only the switch.
    if found.installed.as_deref() == Some(source.commit.as_str()) {
        return Ok(take_over(tools, link).await);
    }
    if found.toolchain != Some(true) {
        return Err(HostError::new(
            K::NoToolchain,
            format!(
                "{} has no Rust toolchain (cargo), so this build cannot be made there",
                link.target
            ),
        ));
    }
    let token = new_token();
    if !valid_token(&token) {
        return Err(HostError::new(
            K::CommandFailed,
            "no lock token for the build",
        ));
    }
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(BUILD_MAX_SECS);
    let folder = take_folder(&remote, &source.commit, &token, deadline, on_progress).await;
    let built = match folder {
        Ok(Folder::Held) => build_held(&remote, source, &token, deadline, on_progress)
            .await
            .map(|()| true),
        Ok(Folder::Installed) => Ok(false),
        Err(err) => Err(err),
    };
    // Given back whatever happened; one left behind is taken over after [`STALE_SECS`].
    let _ = remote
        .run(&release_command(link.shell, &token), K::CommandFailed)
        .await;
    built?;
    Ok(take_over(tools, link).await)
}

/// Waits until `token` holds the build folder there, at most until `deadline`.
async fn take_folder(
    remote: &Remote<'_>,
    commit: &str,
    token: &str,
    deadline: tokio::time::Instant,
    on_progress: &(dyn Fn(BuildProgress) + Send + Sync),
) -> Result<Folder, HostError> {
    use HostErrorKind as K;
    let shell = remote.link.shell;
    let mut waited = false;
    loop {
        let out = remote
            .run(&lock_command(shell, token), K::Unreachable)
            .await?;
        if out.lines().any(|l| l.trim() == "lock=stale") {
            tracing::info!(event = "satellite.build_lock_stale", host = %remote.link.target, "took over the build folder a build left behind on the worker machine");
        }
        match parse_lock(&out) {
            Some(Lock::Held) => {
                // Another build may have installed this very commit while this one waited.
                return Ok(if waited && remote.installed(commit).await? {
                    Folder::Installed
                } else {
                    Folder::Held
                });
            }
            Some(Lock::Busy { steps, age }) => {
                if !waited {
                    tracing::info!(event = "satellite.build_lock_wait", host = %remote.link.target, "another build uses the build folder on the worker machine; waiting for it");
                }
                waited = true;
                if age <= FRESH_SECS {
                    on_progress(BuildProgress::Waiting { steps });
                }
            }
            None => {
                return Err(HostError::new(
                    K::CommandFailed,
                    format!(
                        "{} answered the build folder's lock unexpectedly",
                        remote.link.target
                    ),
                ));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(HostError::new(
                K::BuildFailed,
                format!(
                    "another build used the build folder on {} for too long",
                    remote.link.target
                ),
            ));
        }
        tokio::time::sleep(std::time::Duration::from_secs(POLL_SECS)).await;
    }
}

/// Sends the source, builds it and installs the result while `token` holds the folder.
async fn build_held(
    remote: &Remote<'_>,
    source: &Source,
    token: &str,
    deadline: tokio::time::Instant,
    on_progress: &(dyn Fn(BuildProgress) + Send + Sync),
) -> Result<(), HostError> {
    use HostErrorKind as K;
    let link = remote.link;
    let archive = TempArchive(std::env::temp_dir().join(format!(
        "gitoodo-src-{}-{}.tar.gz",
        crate::build_id::short(&source.commit),
        std::process::id()
    )));
    source.archive(&archive.0).await?;
    step(
        &remote.tools.scp,
        &crate::orchestration::dispatch::satellite::scp_args(
            &archive.0.display().to_string(),
            link,
            REMOTE_ARCHIVE,
        ),
        &remote.env,
        K::UploadFailed,
    )
    .await?;
    drop(archive);
    tracing::info!(event = "satellite.source_build", host = %link.target, commit = %crate::build_id::short(&source.commit), "building this build's source on the worker machine");
    let command = build_command(link.shell, &source.commit, token);
    let build = remote.run(&command, K::BuildFailed);
    tokio::pin!(build);
    let poll = std::time::Duration::from_secs(POLL_SECS);
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + poll, poll);
    let built = loop {
        tokio::select! {
            built = &mut build => break built,
            () = tokio::time::sleep_until(deadline) => {
                return Err(HostError::new(
                    K::BuildFailed,
                    format!("the build on {} took longer than {} hours", link.target, BUILD_MAX_SECS / 3600),
                ));
            }
            _ = ticks.tick() => {
                let beat = remote
                    .run(&progress_command(link.shell), K::Unreachable)
                    .await
                    .ok()
                    .and_then(|out| parse_beat(&out));
                if let Some(beat) = beat.filter(|b| b.owner == token && b.age <= FRESH_SECS) {
                    on_progress(BuildProgress::Building { steps: beat.steps });
                }
            }
        }
    };
    match built {
        Ok(out) => {
            if out.lines().any(|l| l.trim() == "relinked=1") {
                tracing::info!(event = "satellite.build_relinked", host = %link.target, "the build no longer linked; cleaned the build folder's profile and built again");
            }
            if let Some(count) = out.lines().find_map(|l| l.trim().strip_prefix("foreign=")) {
                tracing::info!(event = "satellite.build_foreign_ended", host = %link.target, count = %count, "ended builds that still worked in the build folder without its lock");
            }
        }
        Err(err) if err.kind == K::BuildFailed => {
            return Err(HostError::new(
                K::BuildFailed,
                format!(
                    "the build on {} failed: {}",
                    link.target,
                    build_tail(&err.message)
                ),
            ));
        }
        Err(err) => return Err(err),
    }
    remote
        .run(&activate_command(link.shell), K::ActivateFailed)
        .await?;
    // A failed note only means the next update builds again.
    let _ = remote
        .run(
            &installed_command(link.shell, &source.commit),
            K::CommandFailed,
        )
        .await;
    Ok(())
}

#[cfg(test)]
mod tests;
