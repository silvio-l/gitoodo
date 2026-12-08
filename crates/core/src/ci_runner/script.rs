//! The commands Gitoodo runs on the machine for a CI runner: probe, install, status and remove,
//! one for POSIX shells (Linux, macOS) and one for Windows PowerShell each (pure).
//!
//! The registration token never appears in a command: the install command reads it as the first
//! line of its standard input (the ssh session's), keeps it in a shell variable and hands it to
//! the runner program only through that program's own way for a short-lived process: the
//! standard input of Forgejo Runner's registration, the environment variable of the Gitea,
//! GitHub and GitLab registration commands. It is never written to a file, a log or a command
//! line; the runner keeps only the credentials it gets back from the forge, in its own files.
//! Every command prints `key=value` lines on standard output; the runners' own output goes to
//! standard error.

use crate::remote_machine::{RemoteShell, ps_literal};

use super::release::Archive;
use super::{Layout, Os, RunnerKind, ServiceKind};

/// Marker on standard error before the reason of a failed step (`gitoodo-ci-runner-error=<why>`).
pub const ERROR_MARKER: &str = "gitoodo-ci-runner-error=";

/// A value as a single-quoted POSIX shell word.
#[must_use]
pub fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// The POSIX command that runs `script` in `sh` (whatever the login shell is), standard input
/// passed through.
fn in_sh(script: &str) -> String {
    format!("sh -c {}", sh_quote(script))
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Asks the machine for its system, account, home (Windows: local app data) and, on Linux, the
/// systemd user session and lingering.
#[must_use]
pub fn probe_command(shell: RemoteShell) -> String {
    let posix = concat!(
        crate::satellite_host::remote_system!(),
        "printf 'os=%s\\nuser=%s\\nhome=%s\\n' \"$s\" \"$(id -un)\" \"$HOME\"; ",
        "if [ \"$(uname -s)\" = Linux ]; then ",
        "if systemctl --user show-environment >/dev/null 2>&1; then echo systemd=yes; else echo systemd=no; fi; ",
        "printf 'linger=%s\\n' \"$(loginctl show-user \"$(id -un)\" -p Linger --value 2>/dev/null)\"; fi"
    );
    shell.command(
        &in_sh(posix),
        &format!(
            "{}\"os=$s\"; \"user=$([Security.Principal.WindowsIdentity]::GetCurrent().Name)\"; \"home=$HOME\"; \"data=$env:LOCALAPPDATA\"",
            crate::orchestration::dispatch::satellite::PS_SYSTEM
        ),
    )
}

/// The program's command line in the service: the runner's daemon with its configuration.
fn service_args(layout: &Layout) -> Vec<String> {
    let dir = &layout.dir;
    let sep = layout.sep();
    match layout.kind {
        RunnerKind::Forgejo | RunnerKind::Gitea => vec![
            layout.program.clone(),
            "daemon".into(),
            "--config".into(),
            format!("{dir}{sep}config.yml"),
        ],
        RunnerKind::Gitlab => vec![
            layout.program.clone(),
            "run".into(),
            "--config".into(),
            format!("{dir}{sep}config.toml"),
            "--working-directory".into(),
            format!("{dir}{sep}work"),
        ],
        RunnerKind::Github => vec![layout.program.clone()],
    }
}

/// `PATH` for jobs started by the service: the usual tool folders, the user's own first.
fn service_path(layout: &Layout) -> String {
    let home = &layout.home;
    match layout.platform.os {
        Os::Macos => format!(
            "{home}/.local/bin:{home}/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        ),
        _ => format!(
            "{home}/.local/bin:{home}/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
        ),
    }
}

/// The LaunchAgent of the runner (macOS).
#[must_use]
pub fn launch_agent(layout: &Layout) -> String {
    let args: String = service_args(layout)
        .iter()
        .map(|a| format!("<string>{}</string>", xml(a)))
        .collect();
    let log = xml(&format!("{}/runner.log", layout.dir));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\"><dict>\n\
<key>Label</key><string>{label}</string>\n\
<key>ProgramArguments</key><array>{args}</array>\n\
<key>WorkingDirectory</key><string>{dir}</string>\n\
<key>RunAtLoad</key><true/>\n\
<key>KeepAlive</key><true/>\n\
<key>ProcessType</key><string>Background</string>\n\
<key>StandardOutPath</key><string>{log}</string>\n\
<key>StandardErrorPath</key><string>{log}</string>\n\
<key>EnvironmentVariables</key><dict><key>PATH</key><string>{path}</string></dict>\n\
</dict></plist>\n",
        label = super::LAUNCH_AGENT_LABEL,
        dir = xml(&layout.dir),
        path = xml(&service_path(layout)),
    )
}

/// A systemd unit argument, quoted where it holds a space.
fn unit_word(word: &str) -> String {
    if word.contains([' ', '"', '\\']) {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        word.to_owned()
    }
}

/// The systemd user unit of the runner (Linux).
#[must_use]
pub fn systemd_unit(layout: &Layout) -> String {
    let exec: Vec<String> = service_args(layout).iter().map(|a| unit_word(a)).collect();
    format!(
        "[Unit]\n\
Description=Gitoodo CI runner ({program})\n\
After=network-online.target\n\
\n\
[Service]\n\
Type=simple\n\
WorkingDirectory={dir}\n\
ExecStart={exec}\n\
Environment={path}\n\
Restart=on-failure\n\
RestartSec=15\n\
\n\
[Install]\n\
WantedBy=default.target\n",
        program = layout.kind.program(),
        dir = layout.dir,
        exec = exec.join(" "),
        path = unit_word(&format!("PATH={}", service_path(layout))),
    )
}

/// The runner's own configuration (Forgejo/Gitea): its registration file, one job at a time,
/// the labels as host-mode labels (`name:host`, no container), the work folder, no cache server.
#[must_use]
pub fn runner_config(layout: &Layout) -> String {
    let sep = layout.sep();
    let yaml = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let labels: String = layout
        .labels
        .iter()
        .map(|l| format!("    - {}\n", yaml(&format!("{l}:host"))))
        .collect();
    format!(
        "log:\n  level: info\nrunner:\n  file: {file}\n  capacity: 1\n  labels:\n{labels}cache:\n  enabled: false\nhost:\n  workdir_parent: {work}\n",
        file = yaml(&format!("{}{sep}.runner", layout.dir)),
        work = yaml(&format!("{}{sep}work", layout.dir)),
    )
}

/// The command that registers the runner on a POSIX machine; the token is `$token`.
fn posix_register(layout: &Layout) -> String {
    let p = sh_quote(&layout.program);
    let url = sh_quote(&layout.register_url);
    let name = sh_quote(&layout.name);
    match layout.kind {
        // Forgejo Runner takes the token as an answer of its interactive registration only;
        // `printf` is a shell builtin, so the token is in no command line.
        RunnerKind::Forgejo => format!(
            "printf '%s\\n%s\\n%s\\n' {url} \"$token\" {name} | $lim {p} --config \"$dir/config.yml\" register"
        ),
        RunnerKind::Gitea => format!(
            "GITEA_RUNNER_REGISTRATION_TOKEN=\"$token\" $lim {p} --config \"$dir/config.yml\" register --no-interactive --instance {url} --name {name}"
        ),
        RunnerKind::Github => format!(
            "(cd \"$dir/runner\" && ACTIONS_RUNNER_INPUT_TOKEN=\"$token\" $lim ./config.sh --unattended --url {url} --name {name} --labels {labels} --work \"$dir/work\" --replace)",
            labels = sh_quote(&layout.labels.join(","))
        ),
        RunnerKind::Gitlab => format!(
            "CI_SERVER_TOKEN=\"$token\" $lim {p} register --non-interactive --config \"$dir/config.toml\" --url {url} --executor shell --name {name}"
        ),
    }
}

/// Stops the runner's service if there is one (POSIX).
fn posix_stop(layout: &Layout) -> String {
    match layout.service {
        ServiceKind::LaunchAgent => format!(
            "uid=$(id -u); launchctl bootout \"gui/$uid/{l}\" 2>/dev/null || launchctl bootout \"user/$uid/{l}\" 2>/dev/null || true\n",
            l = super::LAUNCH_AGENT_LABEL
        ),
        _ => format!(
            "systemctl --user stop {u} 2>/dev/null || true\n",
            u = super::SYSTEMD_UNIT
        ),
    }
}

/// Writes and starts the runner's service (POSIX); prints `linger=` on Linux.
fn posix_service(layout: &Layout) -> String {
    let def = sh_quote(&layout.service_file);
    match layout.service {
        ServiceKind::LaunchAgent => format!(
            "mkdir -p \"$(dirname {def})\"\ncat > {def} <<'GITOODO_EOF'\n{plist}GITOODO_EOF\nchmod 644 {def}\n\
uid=$(id -u)\nlaunchctl bootstrap \"gui/$uid\" {def} 2>/dev/null || launchctl bootstrap \"user/$uid\" {def} || fail service \"launchctl could not start the runner\"\n",
            plist = launch_agent(layout)
        ),
        _ => format!(
            "systemctl --user show-environment >/dev/null 2>&1 || fail service \"no systemd user session for $(id -un)\"\n\
mkdir -p \"$(dirname {def})\"\ncat > {def} <<'GITOODO_EOF'\n{unit}GITOODO_EOF\n\
systemctl --user daemon-reload\nsystemctl --user enable {u} >/dev/null 2>&1 || fail service \"the runner service could not be enabled\"\n\
systemctl --user restart {u} || fail service \"the runner service did not start\"\n\
me=$(id -un); linger=$(loginctl show-user \"$me\" -p Linger --value 2>/dev/null || true)\n\
if [ \"$linger\" != yes ]; then loginctl enable-linger \"$me\" >/dev/null 2>&1 || true; linger=$(loginctl show-user \"$me\" -p Linger --value 2>/dev/null || true); fi\n\
printf 'linger=%s\\n' \"${{linger:-no}}\"\n",
            unit = systemd_unit(layout),
            u = super::SYSTEMD_UNIT
        ),
    }
}

/// The marker key of the runner's id in its registration file, if it keeps one.
const fn id_key(kind: RunnerKind) -> Option<&'static str> {
    match kind {
        RunnerKind::Forgejo | RunnerKind::Gitea => Some("id"),
        RunnerKind::Github => Some("agentId"),
        RunnerKind::Gitlab => None,
    }
}

/// The files of an earlier registration on the machine, removed before a new one so the runner
/// does not refuse or ask (a runner registered elsewhere is unregistered by "Remove" only).
fn stale_files(layout: &Layout) -> Vec<String> {
    let sep = layout.sep();
    let mut files = vec![layout.marker.clone()];
    if layout.kind == RunnerKind::Github {
        for name in [".credentials", ".credentials_rsaparams"] {
            files.push(format!("{}{sep}runner{sep}{name}", layout.dir));
        }
    }
    files
}

/// Installs, configures, registers (with `register`) and starts the runner on a POSIX machine.
/// Reads the token as the first line of standard input (an empty line without `register`).
#[must_use]
pub fn posix_install(layout: &Layout, sha256: &str, register: bool) -> String {
    let dir = sh_quote(&layout.dir);
    let url = sh_quote(&layout.asset.url);
    let program = sh_quote(&layout.program);
    let version = sh_quote(&layout.asset.version);
    let marker = sh_quote(&layout.marker);
    let place = match layout.asset.archive {
        Archive::Binary => format!("chmod 700 \"$part\"; mv -f \"$part\" {program}"),
        // The registration files in the folder stay when a newer version is unpacked over it.
        Archive::TarGz | Archive::Zip => {
            "mkdir -p \"$dir/runner\"; tar -xzf \"$part\" -C \"$dir/runner\" || fail download \"cannot unpack the download\"; rm -f \"$part\"".to_owned()
        }
    };
    let config = match layout.kind {
        RunnerKind::Forgejo | RunnerKind::Gitea => format!(
            "cat > \"$dir/config.yml\" <<'GITOODO_EOF'\n{}GITOODO_EOF\n",
            runner_config(layout)
        ),
        _ => String::new(),
    };
    let register_step = if register {
        format!(
            "[ -n \"$token\" ] || fail register \"no registration token\"\n{stale}\
{cmd} >&2 || fail register \"the runner could not register at {at}\"\n\
[ -s {marker} ] || fail register \"the runner did not register at {at}\"\n",
            stale = stale_files(layout)
                .iter()
                .map(|f| format!("rm -f {}\n", sh_quote(f)))
                .collect::<String>(),
            cmd = posix_register(layout),
            at = layout.register_url.replace(['"', '$', '`', '\\'], ""),
        )
    } else {
        format!("[ -s {marker} ] || fail register \"the runner is not registered\"\n")
    };
    let print_id = id_key(layout.kind).map_or_else(String::new, |key| {
        format!(
            "id=$(tr -d '\\r\\n' < {marker} | sed -n 's/.*\"{key}\": *\\([0-9][0-9]*\\).*/\\1/p')\nprintf 'runner-id=%s\\n' \"$id\"\n"
        )
    });
    let sha = sh_quote(sha256);
    let script = format!(
        "set -eu\numask 077\ndir={dir}\ntoken=\nIFS= read -r token || true\n\
fresh=; [ -e \"$dir\" ] || fresh=1\n\
fail() {{ case \"$1\" in download|checksum|tool) [ -z \"$fresh\" ] || rm -rf \"$dir\";; esac; printf '{ERROR_MARKER}%s\\n' \"$1\" >&2; shift; [ $# -eq 0 ] || printf '%s\\n' \"$*\" >&2; exit 1; }}\n\
lim=; if command -v timeout >/dev/null 2>&1; then lim='timeout 180'; fi\n\
mkdir -p \"$dir/work\"\n\
{stop}\
if [ \"$(cat \"$dir/version\" 2>/dev/null || true)\" != {version} ] || [ ! -e {program} ]; then\n\
part=\"$dir/download.part\"; rm -f \"$part\"\n\
if command -v curl >/dev/null 2>&1; then curl -fsSL --retry 2 -o \"$part\" {url} || fail download \"cannot download {raw_url}\"\n\
elif command -v wget >/dev/null 2>&1; then wget -q -O \"$part\" {url} || fail download \"cannot download {raw_url}\"\n\
else fail tool \"neither curl nor wget is installed\"; fi\n\
got=$( (sha256sum \"$part\" 2>/dev/null || shasum -a 256 \"$part\") | awk '{{print $1}}')\n\
if [ \"$got\" != {sha} ]; then rm -f \"$part\"; fail checksum \"{raw_url}: expected {sha256}, got $got; nothing was installed\"; fi\n\
{place}\nprintf '%s\\n' {version} > \"$dir/version\"\nfi\n\
{config}{register_step}token=\n{print_id}{service}printf 'installed=%s\\n' {version}\n",
        stop = posix_stop(layout),
        raw_url = layout.asset.url,
        service = posix_service(layout),
    );
    in_sh(&script)
}

/// Prints the runner's state on a POSIX machine: `version=`, `registered=`, `service=` and,
/// on Linux, `linger=`.
#[must_use]
pub fn posix_status(layout: &Layout) -> String {
    let dir = sh_quote(&layout.dir);
    let marker = sh_quote(&layout.marker);
    let def = sh_quote(&layout.service_file);
    let service = match layout.service {
        ServiceKind::LaunchAgent => format!(
            "uid=$(id -u); if launchctl print \"gui/$uid/{l}\" 2>/dev/null | grep -q 'state = running' || launchctl print \"user/$uid/{l}\" 2>/dev/null | grep -q 'state = running'; then echo service=running; elif [ -f {def} ]; then echo service=stopped; else echo service=missing; fi\n",
            l = super::LAUNCH_AGENT_LABEL
        ),
        _ => format!(
            "if systemctl --user is-active --quiet {u} 2>/dev/null; then echo service=running; elif [ -f {def} ]; then echo service=stopped; else echo service=missing; fi\n\
printf 'linger=%s\\n' \"$(loginctl show-user \"$(id -un)\" -p Linger --value 2>/dev/null)\"\n",
            u = super::SYSTEMD_UNIT
        ),
    };
    in_sh(&format!(
        "dir={dir}\nprintf 'version=%s\\n' \"$(cat \"$dir/version\" 2>/dev/null)\"\n\
if [ -s {marker} ]; then echo registered=yes; else echo registered=no; fi\n{service}"
    ))
}

/// Stops and removes the runner's service and deletes its folder on a POSIX machine.
#[must_use]
pub fn posix_remove(layout: &Layout) -> String {
    let dir = sh_quote(&layout.dir);
    let def = sh_quote(&layout.service_file);
    let service = match layout.service {
        ServiceKind::LaunchAgent => format!("{}rm -f {def}\n", posix_stop(layout)),
        _ => format!(
            "systemctl --user disable --now {u} >/dev/null 2>&1 || true\nrm -f {def}\nsystemctl --user daemon-reload 2>/dev/null || true\n",
            u = super::SYSTEMD_UNIT
        ),
    };
    in_sh(&format!(
        "dir={dir}\n{service}case \"$dir\" in */{folder}) rm -rf \"$dir\";; esac\n\
if [ -e \"$dir\" ]; then echo '{ERROR_MARKER}remove' >&2; exit 1; fi\necho removed=yes\n",
        folder = super::FOLDER
    ))
}

/// Connect directly to Task Scheduler. Its PowerShell cmdlets additionally require CIM access,
/// which a Windows SSH user can lack even when allowed to manage their own tasks.
fn ps_find_task() -> String {
    format!(
        r"$scheduler=New-Object -ComObject Schedule.Service; $scheduler.Connect(); $root=$scheduler.GetFolder('\'); $k=$null; try {{ $k=$root.GetTask({task}) }} catch {{ if ($_.Exception.HResult -ne -2147024894) {{ throw }} }}; ",
        task = ps_literal(super::TASK_NAME),
    )
}

/// The PowerShell lines that stop the runner's task and every process of its folder.
fn ps_stop() -> String {
    format!(
        "{find}if ($k -and $k.State -eq 4) {{ $k.Stop(0) }}; \
Get-Process -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and $_.Path.StartsWith($d + '\\', [StringComparison]::OrdinalIgnoreCase) }} | Stop-Process -Force -ErrorAction SilentlyContinue; ",
        find = ps_find_task(),
    )
}

/// The PowerShell command that registers the runner; the token is `$t`.
fn ps_register(layout: &Layout) -> String {
    let p = ps_literal(&layout.program);
    let url = ps_literal(&layout.register_url);
    let name = ps_literal(&layout.name);
    let (var, call) = match layout.kind {
        RunnerKind::Forgejo => {
            return format!(
                r#"@({url}, $t, {name}) | & {p} --config "$d\config.yml" register 2>&1 | ForEach-Object {{ [Console]::Error.WriteLine($_) }}; "#
            );
        }
        RunnerKind::Gitea => (
            "GITEA_RUNNER_REGISTRATION_TOKEN",
            format!(
                "& {p} --config \"$d\\config.yml\" register --no-interactive --instance {url} --name {name}"
            ),
        ),
        RunnerKind::Github => (
            "ACTIONS_RUNNER_INPUT_TOKEN",
            format!(
                "& \"$d\\runner\\config.cmd\" --unattended --url {url} --name {name} --labels {labels} --work \"$d\\work\" --replace",
                labels = ps_literal(&layout.labels.join(","))
            ),
        ),
        RunnerKind::Gitlab => (
            "CI_SERVER_TOKEN",
            format!(
                "& {p} register --non-interactive --config \"$d\\config.toml\" --url {url} --executor shell --shell powershell --name {name}"
            ),
        ),
    };
    format!(
        "$env:{var}=$t; try {{ {call} 2>&1 | ForEach-Object {{ [Console]::Error.WriteLine($_) }} }} finally {{ Remove-Item Env:{var} -ErrorAction SilentlyContinue }}; "
    )
}

fn ps_fail(why: &str, message: &str) -> String {
    format!(
        "[Console]::Error.WriteLine('{ERROR_MARKER}{why}'); [Console]::Error.WriteLine({}); exit 1",
        ps_literal(message)
    )
}

/// Installs, configures, registers (with `register`) and starts the runner on Windows: a
/// scheduled task of the user that starts at their sign-in and right away.
#[must_use]
pub fn windows_install(layout: &Layout, sha256: &str, register: bool) -> String {
    let marker = ps_literal(&layout.marker);
    let program = ps_literal(&layout.program);
    let version = ps_literal(&layout.asset.version);
    let url = ps_literal(&layout.asset.url);
    let place = match layout.asset.archive {
        Archive::Binary => format!("Move-Item -Force -LiteralPath $p -Destination {program}; "),
        Archive::TarGz | Archive::Zip => {
            "$z=\"$p.zip\"; Move-Item -Force -LiteralPath $p -Destination $z; Expand-Archive -Force -LiteralPath $z -DestinationPath \"$d\\runner\"; Remove-Item -Force -LiteralPath $z; ".to_owned()
        }
    };
    let config = match layout.kind {
        RunnerKind::Forgejo | RunnerKind::Gitea => format!(
            "[IO.File]::WriteAllText(\"$d\\config.yml\", {}); ",
            ps_literal(&runner_config(layout))
        ),
        _ => String::new(),
    };
    let register_step = if register {
        format!(
            "if (-not $t) {{ {no_token} }}; {stale}{reg}if (-not (Test-Path -LiteralPath {marker})) {{ {failed} }}; ",
            stale = stale_files(layout)
                .iter()
                .map(|f| format!(
                    "Remove-Item -Force -LiteralPath {} -ErrorAction SilentlyContinue; ",
                    ps_literal(f)
                ))
                .collect::<String>(),
            no_token = ps_fail("register", "no registration token"),
            reg = ps_register(layout),
            failed = ps_fail(
                "register",
                &format!("the runner could not register at {}", layout.register_url)
            ),
        )
    } else {
        format!(
            "if (-not (Test-Path -LiteralPath {marker})) {{ {} }}; ",
            ps_fail("register", "the runner is not registered")
        )
    };
    let print_id = id_key(layout.kind).map_or_else(String::new, |key| {
        format!(
            "$j=Get-Content -Raw -LiteralPath {marker}; if ($j -match '\"{key}\":\\s*(\\d+)') {{ \"runner-id=$($Matches[1])\" }}; "
        )
    });
    let args = service_args(layout);
    let exe = ps_literal(&args[0]);
    let rest: Vec<String> = args[1..]
        .iter()
        .map(|a| format!("\"{}\"", a.replace('"', "")))
        .collect();
    let rest = ps_literal(&rest.join(" "));
    // Task Scheduler constants: executable action (0), logon trigger (9), interactive user (3),
    // limited privileges (0), ignore a second instance (2), create or update (6).
    format!(
        "$t=[Console]::In.ReadLine(); $d={dir}; $fresh=-not (Test-Path -LiteralPath $d); New-Item -ItemType Directory -Force -Path \"$d\\work\" | Out-Null; {stop}\
if ((Get-Content -LiteralPath \"$d\\version\" -ErrorAction SilentlyContinue) -ne {version} -or -not (Test-Path -LiteralPath {program})) {{ \
$p=\"$d\\download.part\"; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; \
try {{ Invoke-WebRequest -UseBasicParsing -Uri {url} -OutFile $p }} catch {{ {drop}{dl_fail} }}; \
$h=(Get-FileHash -Algorithm SHA256 -LiteralPath $p).Hash.ToLower(); \
if ($h -ne {sha}) {{ Remove-Item -Force -LiteralPath $p; {drop}[Console]::Error.WriteLine('{ERROR_MARKER}checksum'); [Console]::Error.WriteLine(\"expected {sha256}, got $h; nothing was installed\"); exit 1 }}; \
{place}Set-Content -LiteralPath \"$d\\version\" -Value {version} }}; \
{config}{register_step}$t=$null; {print_id}\
$u=[Security.Principal.WindowsIdentity]::GetCurrent().Name; $def=$scheduler.NewTask(0); \
$a=$def.Actions.Create(0); $a.Path={exe}; $a.Arguments={rest}; $a.WorkingDirectory=$d; \
$g=$def.Triggers.Create(9); $g.UserId=$u; \
$s=$def.Settings; $s.ExecutionTimeLimit='PT0S'; $s.RestartInterval='PT1M'; $s.RestartCount=999; $s.DisallowStartIfOnBatteries=$false; $s.StopIfGoingOnBatteries=$false; $s.MultipleInstances=2; \
$def.Principal.UserId=$u; $def.Principal.LogonType=3; $def.Principal.RunLevel=0; \
$k=$root.RegisterTaskDefinition({task},$def,6,$u,$null,3); $null=$k.Run($null); \"installed=\" + {version}",
        dir = ps_literal(&layout.dir),
        stop = ps_stop(),
        dl_fail = ps_fail("download", &format!("cannot download {}", layout.asset.url)),
        // A folder this run created goes again when nothing could be put in it.
        drop = "if ($fresh) { Remove-Item -Recurse -Force -LiteralPath $d -ErrorAction SilentlyContinue }; ",
        sha = ps_literal(sha256),
        task = ps_literal(super::TASK_NAME),
    )
}

/// Prints the runner's state on Windows.
#[must_use]
pub fn windows_status(layout: &Layout) -> String {
    format!(
        "$d={dir}; \"version=\" + (Get-Content -LiteralPath \"$d\\version\" -ErrorAction SilentlyContinue | Select-Object -First 1); \
if (Test-Path -LiteralPath {marker}) {{ 'registered=yes' }} else {{ 'registered=no' }}; \
{find} \
if (-not $k) {{ 'service=missing' }} elseif ($k.State -eq 4) {{ 'service=running' }} else {{ 'service=stopped' }}",
        dir = ps_literal(&layout.dir),
        marker = ps_literal(&layout.marker),
        find = ps_find_task(),
    )
}

/// Stops and removes the runner's task and deletes its folder on Windows.
#[must_use]
pub fn windows_remove(layout: &Layout) -> String {
    format!(
        "$d={dir}; {stop}if ($k) {{ $root.DeleteTask({task},0) }}; \
if ($d.EndsWith('\\{folder}') -and (Test-Path -LiteralPath $d)) {{ Remove-Item -Recurse -Force -LiteralPath $d }}; \
if (Test-Path -LiteralPath $d) {{ [Console]::Error.WriteLine('{ERROR_MARKER}remove'); exit 1 }}; 'removed=yes'",
        dir = ps_literal(&layout.dir),
        stop = ps_stop(),
        task = ps_literal(super::TASK_NAME),
        folder = super::FOLDER,
    )
}

/// The install command for the machine's shell.
#[must_use]
pub fn install_command(
    shell: RemoteShell,
    layout: &Layout,
    sha256: &str,
    register: bool,
) -> String {
    shell.command(
        &posix_install(layout, sha256, register),
        &windows_install(layout, sha256, register),
    )
}

/// The status command for the machine's shell.
#[must_use]
pub fn status_command(shell: RemoteShell, layout: &Layout) -> String {
    shell.command(&posix_status(layout), &windows_status(layout))
}

/// The remove command for the machine's shell.
#[must_use]
pub fn remove_command(shell: RemoteShell, layout: &Layout) -> String {
    shell.command(&posix_remove(layout), &windows_remove(layout))
}
