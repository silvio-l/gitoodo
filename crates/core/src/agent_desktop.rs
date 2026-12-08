//! Agent Desktop (`agent-desktop` on npm, Apache-2.0): desktop control for workers through the
//! operating system's accessibility tree. Gitoodo installs it below its own assistant prefix,
//! reads the version-matched skills compiled into the binary and reports the permission state.
//! On Windows an SSH session cannot see the desktop, so commands from there run once as a
//! scheduled task in the user's interactive session (never as SYSTEM, never elevated).
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

/// The npm package; `@latest` is resolved at install time so every setup gets the current one.
pub const PACKAGE: &str = "agent-desktop";
/// Upper bound for one JSON reply (skills with references are well below this).
const REPLY_LIMIT: usize = 4 * 1024 * 1024;

/// Folder of the installed package below the npm prefix `root`.
#[must_use]
pub fn package_dir(root: &Path) -> PathBuf {
    if cfg!(windows) {
        root.join("node_modules").join(PACKAGE)
    } else {
        root.join("lib/node_modules").join(PACKAGE)
    }
}

/// The native executable for this computer inside the package (the npm entry is a Node shim).
#[must_use]
pub fn native(root: &Path) -> Option<PathBuf> {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        "linux" => "linux",
        _ => return None,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => return None,
    };
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let path = package_dir(root)
        .join("bin")
        .join(format!("agent-desktop-{os}-{arch}{ext}"));
    path.is_file().then_some(path)
}

/// The npm prefix the worker setup installs into (`~/.local/share/gitoodo/assistants`).
#[must_use]
pub fn prefix() -> Option<PathBuf> {
    crate::agent::detect::home_dir().map(|home| {
        home.join(".local")
            .join("share")
            .join("gitoodo")
            .join("assistants")
    })
}

/// Agent Desktop as the worker setup installed it on this computer.
#[must_use]
pub fn installed() -> Option<PathBuf> {
    native(&prefix()?)
}

/// One permission as Agent Desktop reports it (`granted`, `denied`, `not_determined`, `unknown`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    pub name: String,
    pub state: String,
}

/// Whether a permission blocks desktop control. Automation is requested per target app on first
/// use, so its unknown state is not a missing grant.
#[must_use]
pub fn blocking(permission: &Permission) -> bool {
    permission.name != "automation" && permission.state != "granted"
}

/// Parses `agent-desktop permissions` (`{"data":{"accessibility":{"state":..},..}}`).
#[must_use]
pub fn parse_permissions(reply: &[u8]) -> Option<Vec<Permission>> {
    let value: serde_json::Value = serde_json::from_slice(reply).ok()?;
    let data = value.get("data")?;
    let linux = data.get("platform").and_then(|p| p.as_str()) == Some("linux");
    let data = data.get("permissions").unwrap_or(data).as_object()?;
    let mut all: Vec<Permission> = data
        .iter()
        .filter_map(|(name, entry)| {
            let state = entry.get("state")?.as_str()?;
            // Linux capture is negotiated separately (Wayland portal or X11).
            // Neither state is a missing OS grant for accessibility actions.
            if linux && name == "screen_recording" && matches!(state, "unknown" | "not_required") {
                return None;
            }
            Some(Permission {
                name: name.clone(),
                state: state.to_owned(),
            })
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    Some(all)
}

/// An SSH worker inherits a tty environment. Use the same user's graphical session for
/// native desktop commands. Keep explicit display settings and import only desktop addresses.
pub fn session_command(binary: &Path) -> std::process::Command {
    let command = std::process::Command::new(binary);
    #[cfg(target_os = "linux")]
    let mut command = command;
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
        && let Some(bytes) = crate::desktop_access::run_blocking(
            Path::new("/usr/bin/systemctl"),
            &["--user", "show-environment", "--output=json"],
            Duration::from_secs(3),
        )
        && let Ok(environment) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && (environment["DISPLAY"].is_string() || environment["WAYLAND_DISPLAY"].is_string())
    {
        for name in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XAUTHORITY",
            "XDG_SESSION_TYPE",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "AT_SPI_BUS_ADDRESS",
        ] {
            if let Some(value) = environment[name].as_str() {
                command.env(name, value);
            }
        }
    }
    command
}

/// Runs the native binary with `args` and returns stdout when it exits successfully.
pub async fn run(binary: &Path, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    let output = tokio::time::timeout(
        timeout,
        tokio::process::Command::from(session_command(binary))
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    (output.status.success() && output.stdout.len() <= REPLY_LIMIT).then_some(output.stdout)
}

/// The version string of the native binary (`agent-desktop version`).
pub async fn version(binary: &Path) -> Option<String> {
    let reply = run(binary, &["version"], Duration::from_secs(20)).await?;
    let value: serde_json::Value = serde_json::from_slice(&reply).ok()?;
    let data = value.get("data")?;
    data.get("version")
        .or_else(|| data.get("cli"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

/// Where the npm registry names the newest published version.
const LATEST_URL: &str = "https://registry.npmjs.org/agent-desktop/latest";

/// A plain dotted version as npm publishes it (`1.2.3`, optionally `-beta.1`).
#[must_use]
pub fn plain_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 40
        && text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// The newest version on the npm registry; `None` when it cannot be reached.
pub async fn latest_version() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .ok()?;
    let value: serde_json::Value = client
        .get(LATEST_URL)
        .header("accept", "application/json")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let version = value.get("version")?.as_str()?;
    plain_version(version).then(|| version.to_owned())
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Whether `candidate` is a newer release than `installed` (numeric parts; a pre-release of
/// the same numbers is not newer).
#[must_use]
pub fn newer(candidate: &str, installed: &str) -> bool {
    let (a, b) = (numbers(candidate), numbers(installed));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

/// The skill folders of the assistants Gitoodo serves: Claude Code, Codex and others that read
/// the shared folder, and Gemini CLI.
#[must_use]
pub fn skill_dirs(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".claude/skills"),
        home.join(".agents/skills"),
        home.join(".gemini/skills"),
    ]
}

/// Agent Desktop's permission state on this computer. Windows needs no grants (an empty list).
pub async fn local_permissions(binary: &Path) -> Option<Vec<Permission>> {
    if cfg!(windows) {
        return Some(Vec::new());
    }
    let reply = run(binary, &["status"], Duration::from_secs(30)).await?;
    parse_permissions(&reply)
}

/// The names of the skills [`skills`] would copy (core skill plus this platform's), read fast.
pub async fn skill_names(binary: &Path) -> Option<Vec<String>> {
    let list = run(binary, &["skills", "list"], Duration::from_secs(20)).await?;
    let value: serde_json::Value = serde_json::from_slice(&list).ok()?;
    Some(
        value
            .get("data")?
            .get("skills")?
            .as_array()?
            .iter()
            .filter(|entry| {
                entry.get("name").and_then(|n| n.as_str()) == Some(PACKAGE)
                    || entry.get("platform").is_some()
                        && entry.get("current").and_then(serde_json::Value::as_bool) == Some(true)
            })
            .filter_map(|entry| entry.get("name")?.as_str().map(str::to_owned))
            .filter(|name| {
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            })
            .collect(),
    )
}

/// A skill read from the binary: its folder name and files (`SKILL.md`, `references/*.md`).
pub struct SkillCopy {
    pub name: String,
    pub files: Vec<(String, Vec<u8>)>,
}

fn content(reply: &[u8]) -> Option<Vec<u8>> {
    let value: serde_json::Value = serde_json::from_slice(reply).ok()?;
    let text = value.get("data")?.get("content")?.as_str()?;
    (!text.trim().is_empty()).then(|| text.as_bytes().to_vec())
}

fn safe_reference(name: &str) -> bool {
    let mut parts = name.split('/');
    parts.next() == Some("references")
        && parts.next().is_some_and(|file| {
            file.ends_with(".md")
                && !file.starts_with('.')
                && file
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
        && parts.next().is_none()
}

/// The core skill and this computer's platform skill, exactly as the installed version ships them.
pub async fn skills(binary: &Path) -> Option<Vec<SkillCopy>> {
    let list = run(binary, &["skills", "list"], Duration::from_secs(20)).await?;
    let value: serde_json::Value = serde_json::from_slice(&list).ok()?;
    let entries = value.get("data")?.get("skills")?.as_array()?;
    let mut copies = Vec::new();
    for entry in entries {
        let Some(name) = entry.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let platform = entry.get("platform").is_some();
        let current = entry.get("current").and_then(serde_json::Value::as_bool) == Some(true);
        if !(name == "agent-desktop" || platform && current) {
            continue;
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return None;
        }
        let main = content(&run(binary, &["skills", "get", name], Duration::from_secs(20)).await?)?;
        let mut files = vec![("SKILL.md".to_owned(), main)];
        for reference in entry
            .get("references")
            .and_then(|r| r.as_array())
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
        {
            if !safe_reference(reference) {
                return None;
            }
            let text = content(
                &run(
                    binary,
                    &["skills", "get", name, reference],
                    Duration::from_secs(20),
                )
                .await?,
            )?;
            files.push((reference.to_owned(), text));
        }
        copies.push(SkillCopy {
            name: name.to_owned(),
            files,
        });
    }
    copies
        .iter()
        .any(|c| c.name == "agent-desktop")
        .then_some(copies)
}

/// Whether this process runs without access to the interactive desktop (an SSH session on
/// Windows), so desktop commands must go through [`interactive`].
#[must_use]
pub fn needs_bridge() -> bool {
    cfg!(windows)
        && (std::env::var_os("SSH_CONNECTION").is_some()
            || std::env::var_os("SSH_CLIENT").is_some())
}

/// PowerShell that runs one Agent Desktop command once in the signed-in user's interactive
/// session through a short-lived scheduled task, forwards its output and exit code and removes
/// the task. `$request` (base64 JSON `{binary, arguments}`) and `$limit` are prepended.
///
/// The task goes through the Task Scheduler's COM interface, not the ScheduledTasks cmdlets: they
/// run over WMI, and an SSH logon carries the NETWORK SID, so WMI treats a standard account as a
/// remote caller and denies it without Remote Enable on the namespace (0x80041003).
const BRIDGE: &str = r#"
$ErrorActionPreference = 'Stop'
$req = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($request)) | ConvertFrom-Json
$identity = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$scheduler = New-Object -ComObject Schedule.Service
$scheduler.Connect()
$root = $scheduler.GetFolder('\')
# Sweep leftovers of earlier calls: a caller killed mid-call (closed SSH session, outer timeout)
# skips the finally block below, and a task still running then is left behind. Two hours exceed
# the longest limit, so no running call is touched.
try {
    $stale = [DateTime]::Now.AddHours(-2)
    # State 4 is running.
    @($root.GetTasks(1)) | Where-Object { $_.Name -like 'gitoodo-desktop-*' } | ForEach-Object {
        $old = Join-Path $env:LOCALAPPDATA $_.Name
        if ($_.State -ne 4 -and (!(Test-Path $old) -or (Get-Item $old).CreationTime -lt $stale)) {
            try { $root.DeleteTask($_.Name, 0) } catch {}
        }
    }
    Get-ChildItem $env:LOCALAPPDATA -Directory -Filter 'gitoodo-desktop-*' -ErrorAction SilentlyContinue |
        Where-Object { $_.CreationTime -lt $stale } |
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
} catch {}
$name = 'gitoodo-desktop-' + [Guid]::NewGuid().ToString('N')
$dir = Join-Path $env:LOCALAPPDATA $name
New-Item -ItemType Directory $dir | Out-Null
$registered = $false
$answered = $false
$code = 1
try {
    @{ binary = [string]$req.binary; arguments = [string[]]@($req.arguments) } | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $dir 'request.json') -Encoding UTF8
    @'
$ErrorActionPreference = 'Stop'
$dir = Split-Path $MyInvocation.MyCommand.Path
# One argument for a Windows command line (CommandLineToArgvW rules).
function Quote([string]$a) {
    if ($a.Length -gt 0 -and $a -notmatch '[\s"]') { return $a }
    '"' + (($a -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
}
try {
    $r = Get-Content (Join-Path $dir 'request.json') -Raw | ConvertFrom-Json
    $si = New-Object Diagnostics.ProcessStartInfo
    $si.FileName = [string]$r.binary
    $si.Arguments = (@($r.arguments) | ForEach-Object { Quote ([string]$_) }) -join ' '
    $si.UseShellExecute = $false
    $si.CreateNoWindow = $true
    $si.RedirectStandardOutput = $true
    $si.RedirectStandardError = $true
    $p = [Diagnostics.Process]::Start($si)
    # Unbuffered, so the file length shows what has arrived.
    $files = @('stdout.txt', 'stderr.txt') | ForEach-Object { New-Object IO.FileStream((Join-Path $dir $_), [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::ReadWrite, 1) }
    $copies = @($p.StandardOutput.BaseStream.CopyToAsync($files[0]), $p.StandardError.BaseStream.CopyToAsync($files[1]))
    # Wait for Agent Desktop itself, not for the end of its output: an app started by `launch`
    # inherits the pipes and keeps them open as long as it runs (#1175).
    $p.WaitForExit()
    $code = $p.ExitCode
    # What it wrote before exiting is in the pipes; take it until both end or nothing new comes.
    $last = -1; $quiet = 0
    for ($i = 0; $i -lt 50 -and $quiet -lt 3; $i++) {
        if (@($copies | Where-Object { !$_.IsCompleted }).Count -eq 0) { break }
        Start-Sleep -Milliseconds 100
        $now = ($files | ForEach-Object { $_.Length } | Measure-Object -Sum).Sum
        if ($now -eq $last) { $quiet++ } else { $quiet = 0; $last = $now }
    }
    $files | ForEach-Object { try { $_.Dispose() } catch {} }
    $code | Set-Content (Join-Path $dir 'exit.pending')
} catch {
    try { [string]$_ | Add-Content (Join-Path $dir 'stderr.txt') } catch {}
    1 | Set-Content (Join-Path $dir 'exit.pending')
}
Move-Item (Join-Path $dir 'exit.pending') (Join-Path $dir 'exit.txt')
'@ | Set-Content (Join-Path $dir 'run.ps1') -Encoding UTF8
    $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $definition = $scheduler.NewTask(0)
    $action = $definition.Actions.Create(0)
    $action.Path = Join-Path $env:SystemRoot 'System32\conhost.exe'
    $action.Arguments = '--headless "' + $ps + '" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + (Join-Path $dir 'run.ps1') + '"'
    # Logon type 3 (interactive token): only in the session where this user is signed in; run level 0: limited.
    $definition.Principal.UserId = $identity
    $definition.Principal.LogonType = 3
    $definition.Principal.RunLevel = 0
    # Normal priority: the scheduler default (7) can starve even the status probe during builds.
    $definition.Settings.Priority = 4
    $definition.Settings.DisallowStartIfOnBatteries = $false
    $definition.Settings.StopIfGoingOnBatteries = $false
    $definition.Settings.ExecutionTimeLimit = 'PT' + $limit + 'S'
    # Flags 6: create or update; logon type 3 again for the registration.
    $task = $root.RegisterTaskDefinition($name, $definition, 6, $null, $null, 3)
    $registered = $true
    $null = $task.Run($null)
    $deadline = [DateTime]::UtcNow.AddSeconds($limit)
    while (!(Test-Path (Join-Path $dir 'exit.txt'))) {
        if ([DateTime]::UtcNow -gt $deadline) {
            [Console]::Error.WriteLine('agent-desktop: no interactive Windows session answered; sign in on that computer and keep it unlocked. Delivery is unknown; observe before retrying.')
            exit 124
        }
        Start-Sleep -Milliseconds 200
    }
    $answered = $true
    # The bytes as Agent Desktop wrote them (UTF-8), without a decoding step on the way.
    foreach ($f in @(@('stdout.txt', [Console]::OpenStandardOutput()), @('stderr.txt', [Console]::OpenStandardError()))) {
        try {
            $bytes = [IO.File]::ReadAllBytes((Join-Path $dir $f[0]))
            $f[1].Write($bytes, 0, $bytes.Length)
            $f[1].Flush()
        } catch {}
    }
    $code = [int](Get-Content (Join-Path $dir 'exit.txt'))
} finally {
    if ($registered) {
        # Stopping a task that answered could end what it started (an app from `launch`).
        if (!$answered) { try { $task.Stop(0) } catch {} }
        try { $root.DeleteTask($name, 0) } catch {}
    }
    Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
}
exit $code
"#;

/// The PowerShell program for [`BRIDGE`] with its inputs; arguments travel as base64 JSON so no
/// quoting layer can change them.
#[must_use]
pub fn bridge_script(binary: &Path, args: &[String], limit_secs: u32) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let request = serde_json::json!({ "binary": binary.to_string_lossy(), "arguments": args });
    format!(
        // Without this, loading the scheduled-task module writes progress records (CLIXML) to stderr.
        "$ProgressPreference = 'SilentlyContinue'\n$request = '{}'\n$limit = {}\n{BRIDGE}",
        STANDARD.encode(request.to_string()),
        limit_secs.clamp(5, 3600)
    )
}

/// The arguments of `powershell.exe` that run `script` as it is (UTF-16 base64, so no quoting
/// layer can change it).
#[must_use]
pub fn powershell_args(script: &str) -> Vec<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let encoded: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    [
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([STANDARD.encode(encoded)])
    .collect()
}

fn bridge_command(binary: &Path, args: &[String], limit: u32) -> std::process::Command {
    let script = bridge_script(binary, args, limit);
    let mut command = std::process::Command::new("powershell.exe");
    command.args(powershell_args(&script)).stdin(Stdio::null());
    command
}

/// Runs Agent Desktop with `args` in the interactive session (Windows, from SSH) and returns its
/// exit code; stdout and stderr pass through.
pub fn interactive(binary: &Path, args: &[String]) -> std::io::Result<i32> {
    let limit = std::env::var("GITOODO_DESKTOP_TIMEOUT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    let status = bridge_command(binary, args, limit).status()?;
    Ok(status.code().unwrap_or(1))
}

/// Like [`interactive`], but captures stdout; `None` when the command failed or no interactive
/// session answered within `limit` seconds.
#[must_use]
pub fn interactive_output(binary: &Path, args: &[String], limit: u32) -> Option<Vec<u8>> {
    let output = bridge_command(binary, args, limit)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (output.status.success() && output.stdout.len() <= REPLY_LIMIT).then_some(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_parse_and_automation_does_not_block() {
        let reply = br#"{"version":"2.6","ok":true,"command":"permissions","data":{"accessibility":{"state":"granted"},"automation":{"state":"unknown"},"screen_recording":{"state":"denied"}}}"#;
        let all = parse_permissions(reply).unwrap();
        assert_eq!(all.len(), 3);
        let missing: Vec<_> = all
            .iter()
            .filter(|p| blocking(p))
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(missing, ["screen_recording"]);
        assert!(parse_permissions(b"not json").is_none());
    }

    #[test]
    fn linux_capture_does_not_block_semantic_control() {
        for capture in ["unknown", "not_required"] {
            let status = serde_json::json!({"data":{"platform":"linux","permissions":{
                "accessibility":{"state":"denied"}, "screen_recording":{"state":capture}
            }}});
            let permissions = parse_permissions(status.to_string().as_bytes()).unwrap();
            assert_eq!(permissions.len(), 1);
            assert_eq!(permissions[0].name, "accessibility");
            assert!(blocking(&permissions[0]));
        }
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("1.0.0", "0.99"));
        assert!(!newer("1.2.3", "1.2.3"));
        assert!(!newer("1.2.3-beta.1", "1.2.3"));
        assert!(!newer("1.2.2", "1.2.3"));
        assert!(plain_version("0.4.1"));
        assert!(!plain_version("latest"));
        assert!(!plain_version("1.0; rm"));
    }

    #[test]
    fn only_plain_reference_files_are_written() {
        assert!(safe_reference("references/workflows.md"));
        assert!(!safe_reference("references/../../x.md"));
        assert!(!safe_reference("../SKILL.md"));
        assert!(!safe_reference("references/.hidden.md"));
        assert!(!safe_reference("references/a/b.md"));
    }

    #[test]
    fn bridge_arguments_are_encoded_not_interpolated() {
        let script = bridge_script(
            Path::new(r"C:\x\agent-desktop.exe"),
            &[
                "type".into(),
                "@e1".into(),
                "'; Remove-Item -Recurse C:\\".into(),
            ],
            30,
        );
        assert!(!script.contains("Remove-Item -Recurse C:"));
        // Progress output would reach the caller as CLIXML noise on stderr.
        assert!(script.starts_with("$ProgressPreference = 'SilentlyContinue'\n$request = '"));
        assert!(script.contains("$limit = 30"));
        assert!(script.contains("$definition.Settings.Priority = 4"));
        // Leftovers of killed calls are swept before a new task is registered (#1538).
        let sweep = script.find("$root.DeleteTask($_.Name, 0)").unwrap();
        assert!(sweep < script.find("$root.RegisterTaskDefinition($name").unwrap());
        // The task waits for Agent Desktop, not for the end of output pipes an app started by
        // `launch` inherits, and a task that answered is not stopped (#1175).
        assert!(script.contains("$p.WaitForExit()"));
        assert!(!script.contains("1> (Join-Path"));
        assert!(script.contains("if (!$answered) { try { $task.Stop(0) }"));
    }

    #[test]
    fn the_bridge_reaches_the_task_scheduler_without_wmi() {
        // The ScheduledTasks cmdlets run over WMI, which denies a standard account signed in
        // over SSH (a remote caller to WMI) without Remote Enable on the namespace.
        let script = bridge_script(Path::new(r"C:\x\agent-desktop.exe"), &[], 30);
        assert!(script.contains("New-Object -ComObject Schedule.Service"));
        for cmdlet in ["ScheduledTask", "Cim", "Wmi"] {
            assert!(!script.contains(cmdlet), "{cmdlet}");
        }
    }
}
