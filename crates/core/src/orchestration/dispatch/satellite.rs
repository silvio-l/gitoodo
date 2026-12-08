//! Pure rules for satellite hosts (spec 7.9): version comparison, the unreachable policy and the
//! SSH command line. No I/O; the bridge lives in `satellite_client`.

use super::lease::LeaseState;
use crate::remote_machine::{RemoteShell, SignIn};

/// Result of comparing the satellite's version with this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionCheck {
    Match,
    /// The satellite runs an older or newer build, or something unparsable.
    Mismatch(String),
}

fn parse(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.trim().split('.');
    let p = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(p)
}

/// Compares versions. The protocol is only guaranteed between equal builds, so anything but an
/// exact match is a mismatch with a message that names the fix and a command to check.
#[must_use]
pub fn compare_versions(local: &str, remote: &str, ssh_target: &str) -> VersionCheck {
    let check = format!("check with: ssh {ssh_target} gitoodo --version");
    match (parse(local), parse(remote)) {
        (Some(l), Some(r)) if l == r => VersionCheck::Match,
        (Some(l), Some(r)) if r < l => VersionCheck::Mismatch(format!(
            "satellite {ssh_target} runs gitoodo {remote}, older than {local}; install the same version there ({check})"
        )),
        (Some(_), Some(_)) => VersionCheck::Mismatch(format!(
            "satellite {ssh_target} runs gitoodo {remote}, newer than {local}; update this machine ({check})"
        )),
        _ => VersionCheck::Mismatch(format!(
            "cannot read the version `{remote}` of satellite {ssh_target} ({check})"
        )),
    }
}

/// Whether `remote` is a newer version than `local` (pure). A worker machine with a newer Gitoodo
/// is never replaced by an older build automatically: this app is the one to update.
#[must_use]
pub fn remote_is_newer(local: &str, remote: &str) -> bool {
    matches!((parse(local), parse(remote)), (Some(l), Some(r)) if r > l)
}

/// Marks every error that means "the satellite runs an outdated build": the dispatcher sorts a
/// refused start by it (`fault::FaultKind::Outdated`), never as a git or copy error.
pub const OUTDATED_BUILD: &str = "outdated build";

/// Marks a refused start on a worker machine whose agent follows the main computer's sign-in
/// while that one runs out and the renewed one has not arrived there yet (#1634, #1673). The
/// dispatcher lets the start wait for the renewed sign-in instead of counting it as a fault.
pub const SIGN_IN_RENEWING: &str = "the renewed one has not arrived yet";

/// One side of a handshake: version, build identity (`build_id`), system and processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildSide<'a> {
    pub version: &'a str,
    /// `None`: this side cannot name its build (an older satellite, or a hash that failed here).
    pub build: Option<&'a str>,
    /// `std::env::consts::OS` (`macos`, `linux`, `windows`).
    pub os: &'a str,
    /// `std::env::consts::ARCH`; `None` from older satellites.
    pub arch: Option<&'a str>,
    /// The Git commit of the build (`build_id::commit`, #1465); `None` from older satellites and
    /// builds without Git metadata.
    pub commit: Option<&'a str>,
    /// The satellite protocol (`dispatcher_rpc::PROTOCOL`); `None` from older satellites.
    pub protocol: Option<u32>,
}

/// Result of comparing a satellite's build with this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildCheck {
    /// Same version, and the same build where builds can be compared.
    Current,
    /// Another version: the protocol is not guaranteed, the satellite is not used (message with
    /// the fix, see [`compare_versions`]).
    OtherVersion(String),
    /// Same version, but another build on the same system and processor (or an older satellite
    /// that cannot name its build), or a build on another system that speaks another protocol or
    /// comes from another source state (#1435): it may lack fixes, so it gets no new worker until
    /// it was updated (by itself, #1181, #1465). Workers already running there are kept.
    OutdatedBuild(String),
}

/// Compares a satellite's handshake with this build (pure). Builds are compared only when the
/// satellite has this build's system and processor, because only then this very binary is
/// installed there; a satellite that names no build next to a local one counts as outdated
/// (its processor is then unknown and assumed to be this one). On other systems the commit and
/// the protocol decide (#1465): another protocol or another commit (or none next to a local one)
/// is an outdated build as well (#1435), since every dev build has the same version. On the same
/// system the checksum is binding; only when this binary's checksum is unknown the commit is the
/// hint (#1166).
#[must_use]
pub fn compare_builds(
    local: &BuildSide<'_>,
    remote: &BuildSide<'_>,
    ssh_target: &str,
) -> BuildCheck {
    if let VersionCheck::Mismatch(message) =
        compare_versions(local.version, remote.version, ssh_target)
    {
        return BuildCheck::OtherVersion(message);
    }
    let version = remote.version.trim();
    let same_platform =
        local.os == remote.os && remote.arch.is_none_or(|arch| local.arch == Some(arch));
    if !same_platform {
        return match (local.protocol, remote.protocol) {
            (Some(here), Some(there)) if here != there => BuildCheck::OutdatedBuild(format!(
                "{OUTDATED_BUILD}: {ssh_target} runs a build of gitoodo {version} with protocol {there}, this one speaks {here}; Gitoodo updates it by itself"
            )),
            _ => match local.commit {
                Some(want) if remote.commit != Some(want) => BuildCheck::OutdatedBuild(format!(
                    "{OUTDATED_BUILD}: {ssh_target} runs gitoodo {version} from {}, this one is from {}; Gitoodo updates it by itself",
                    remote
                        .commit
                        .map_or("an older source state", |c| c.get(..12).unwrap_or(c)),
                    want.get(..12).unwrap_or(want),
                )),
                _ => BuildCheck::Current,
            },
        };
    }
    let Some(want) = local.build else {
        // #1166: without this binary's checksum the commit is the hint; the checksum stays
        // binding whenever it is known.
        return match local.commit {
            Some(want) if remote.commit != Some(want) => BuildCheck::OutdatedBuild(format!(
                "{OUTDATED_BUILD}: {ssh_target} runs another build of gitoodo {version} (from {}, this one is from {}); Gitoodo updates it by itself",
                remote
                    .commit
                    .map_or("an unnamed source state", |c| c.get(..12).unwrap_or(c)),
                want.get(..12).unwrap_or(want),
            )),
            _ => BuildCheck::Current,
        };
    };
    match remote.build {
        Some(got) if got == want => BuildCheck::Current,
        Some(got) => BuildCheck::OutdatedBuild(format!(
            "{OUTDATED_BUILD}: {ssh_target} runs another build of gitoodo {version} (build {}, this one is {}); Gitoodo updates it by itself",
            crate::build_id::short(got),
            crate::build_id::short(want),
        )),
        None => BuildCheck::OutdatedBuild(format!(
            "{OUTDATED_BUILD}: {ssh_target} runs an older build of gitoodo {version} that does not name its build; Gitoodo updates it by itself"
        )),
    }
}

/// Whether a satellite's error reply means it did not understand the request (pure): an older
/// build refuses what it does not know. Such a refusal is an outdated build, not a git error.
#[must_use]
pub fn refused_as_unknown(message: &str) -> bool {
    message.starts_with("bad request:") || message == "the satellite does not handle this request"
}

/// What to do with a lease of a worker that runs on a satellite (spec 7.9 table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseAction {
    /// Nothing to do.
    Keep,
    /// Renew: the satellite answers and still lists the worker.
    Renew,
    /// Unreachable, lease expired but within grace: wait.
    Wait,
    /// Unreachable past the grace, or the satellite no longer has the worker: free the issue.
    Release,
}

/// Decides per lease. `reachable` and `listed` describe the last poll of the satellite.
#[must_use]
pub fn lease_action(reachable: bool, listed: bool, state: LeaseState) -> LeaseAction {
    match (reachable, listed, state) {
        (true, true, _) => LeaseAction::Renew,
        (true, false, _) => LeaseAction::Release,
        (false, _, LeaseState::Live) => LeaseAction::Keep,
        (false, _, LeaseState::Expired) => LeaseAction::Wait,
        (false, _, LeaseState::Abandoned) => LeaseAction::Release,
    }
}

/// How to reach a satellite: the `ssh` target, its stored port and its sign-in (#446). Every
/// connection (bridge, probe, install) is built from this, so a machine is used exactly as the
/// add assistant checked it. A password is never part of it: the sign-in only names the askpass
/// helper and the keychain account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// What is passed to `ssh` (`host`, `user@host` or a config alias).
    pub target: String,
    /// Stored port; `None` leaves it to the user's ssh config (default 22).
    pub port: Option<u16>,
    pub sign_in: SignIn,
    /// The shell its ssh server runs commands in (#958): every command is written for it.
    pub shell: RemoteShell,
    /// Further `ssh` options (`-o key=value` pairs) for this connection only: the last working
    /// address of a machine whose name does not resolve, pinned to the name's host key
    /// (`last_address`, #2537). Empty for a direct connection.
    pub extra: Vec<String>,
}

impl Default for Link {
    fn default() -> Self {
        Self::key("")
    }
}

impl Link {
    /// Key sign-in on the default port (the user's keys and agent).
    #[must_use]
    pub fn key(target: &str) -> Self {
        Self {
            target: target.to_owned(),
            port: None,
            sign_in: SignIn::Key,
            shell: RemoteShell::Posix,
            extra: Vec::new(),
        }
    }

    /// The command a person runs to check the machine by hand, with the stored port (#1335).
    #[must_use]
    pub fn check_command(&self) -> String {
        match self.port {
            Some(port) => format!("ssh -p {port} {} gitoodo --version", self.target),
            None => format!("ssh {} gitoodo --version", self.target),
        }
    }

    /// The same link for a machine whose ssh server runs `shell`.
    #[must_use]
    pub const fn with_shell(mut self, shell: RemoteShell) -> Self {
        self.shell = shell;
        self
    }

    /// Environment for the `ssh`/`scp` child: the askpass helper and account name for a password
    /// sign-in, nothing for a key.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        self.sign_in.env()
    }

    /// Options shared by `ssh` and `scp`: the sign-in (`BatchMode` for a key, so it never
    /// prompts), a pinned host key check for a password (it is not `BatchMode`, so an unknown
    /// host key must not become a question) and the connect timeout.
    fn common(&self) -> Vec<String> {
        let mut args: Vec<String> = self
            .sign_in
            .options()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if matches!(self.sign_in, SignIn::Password { .. }) {
            args.extend(["-o".into(), "StrictHostKeyChecking=yes".into()]);
        }
        args.extend(["-o".into(), "ConnectTimeout=10".into()]);
        args.extend(self.extra.iter().cloned());
        args
    }

    fn port_args(&self, flag: &str) -> Vec<String> {
        self.port
            .map(|p| vec![flag.to_owned(), p.to_string()])
            .unwrap_or_default()
    }
}

/// Arguments after the program name for the bridge. `--` stops option parsing so a target can
/// never be read as an option.
#[must_use]
pub fn ssh_args(link: &Link) -> Vec<String> {
    let mut args = link.common();
    args.extend(
        [
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
        ]
        .map(str::to_owned),
    );
    args.extend(link.port_args("-p"));
    args.extend(["--", link.target.as_str()].map(str::to_owned));
    args.extend(
        bridge_command(link.shell)
            .iter()
            .copied()
            .map(str::to_owned),
    );
    args
}

// Installation, version checks and bridge startup must select the same executable, even when
// a non-interactive SSH shell omits the install directory or has an older CLI on PATH.
macro_rules! remote_executable {
    () => {
        "g=\"$HOME/.local/bin/gitoodo\"; if [ ! -x \"$g\" ]; then g=$(command -v gitoodo 2>/dev/null); fi; "
    };
}
pub(crate) use remote_executable;

/// Starts the installed copy below the home folder; POSIX also supports a manually installed
/// CLI on PATH. Windows SSH shells start in the home folder.
#[must_use]
pub const fn bridge_command(shell: RemoteShell) -> &'static [&'static str] {
    if shell.is_windows() {
        &[r".local\bin\gitoodo.exe", "satellite", "--stdio"]
    } else {
        &[concat!(
            remote_executable!(),
            "[ -n \"$g\" ] || exit 127; exec \"$g\" satellite --stdio"
        )]
    }
}

/// Where a satellite keeps its own copies of the repositories, below its home folder. The main
/// host's clone folder is a path on the main host and means nothing there.
pub const SATELLITE_CLONES: &str = "~/gitoodo/repos";

/// Where a satellite keeps the worktrees when the configured root is a path of the main host.
pub const SATELLITE_WORKTREES: &str = "~/gitoodo/worktrees";

/// The worktree root on a satellite: the configured `dispatch.worktree_root` when it lies below
/// the home folder (`~/…`, expanded by the satellite for its own home), else
/// [`SATELLITE_WORKTREES`]: an absolute path is one of the main host's and means nothing there.
#[must_use]
pub fn worktree_root(configured: &str) -> String {
    let root = configured.trim().replace('\\', "/");
    let root = root.trim_end_matches('/');
    if root == "~" || root.starts_with("~/") {
        root.to_owned()
    } else {
        SATELLITE_WORKTREES.to_owned()
    }
}

/// The worktree of `item` of `repo` (`owner/name`) on a satellite, as sent in a spawn:
/// `<root>/<name>/<segment>` below [`worktree_root`], with `/` separators, which every system
/// reads, whatever system the main host runs.
#[must_use]
pub fn worktree_path_for(
    configured_root: &str,
    repo: &str,
    item: crate::work_key::WorkItem,
) -> String {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    format!(
        "{}/{name}/{}",
        worktree_root(configured_root),
        item.worktree_segment()
    )
}

/// The worktree of issue `number` of `repo` (`owner/name`) on a satellite, as sent in a spawn:
/// `<root>/<name>/<number>` below [`worktree_root`], with `/` separators, which every system
/// reads, whatever system the main host runs.
#[must_use]
pub fn worktree_path(configured_root: &str, repo: &str, number: u64) -> String {
    worktree_path_for(
        configured_root,
        repo,
        crate::work_key::WorkItem::Issue(number),
    )
}

/// The satellite's copy of `repo` (`owner/name`), as sent in a spawn's `Prepare`: below
/// [`SATELLITE_CLONES`], `~` expanded by the satellite.
#[must_use]
pub fn clone_path(repo: &str) -> String {
    let safe: Vec<&str> = repo
        .split('/')
        .filter(|part| !part.is_empty() && *part != "." && *part != "..")
        .collect();
    format!("{SATELLITE_CLONES}/{}", safe.join("/"))
}

/// Exit status of the bridge command when no `gitoodo` is installed on the machine.
pub const NOT_INSTALLED: i32 = 127;

/// Where the installed binary lands on a satellite, relative to the SSH login directory.
pub const REMOTE_BIN_DIR: &str = ".local/bin";
/// Upload name; renamed over `gitoodo` only after the checksum matched.
pub const REMOTE_UPLOAD: &str = ".local/bin/gitoodo.upload";
pub const REMOTE_BIN: &str = ".local/bin/gitoodo";
/// The same on Windows (#958), as `scp` names them (forward slashes, relative to the home folder).
pub const REMOTE_UPLOAD_WINDOWS: &str = ".local/bin/gitoodo.exe.upload";
/// Prints `<hash>  <file>` with whichever tool the satellite has (Linux or macOS).
pub const REMOTE_CHECKSUM: &str = "f=.local/bin/gitoodo.upload; if command -v sha256sum >/dev/null 2>&1; then sha256sum \"$f\"; else shasum -a 256 \"$f\"; fi";
/// Makes the verified upload the installed binary.
pub const REMOTE_ACTIVATE: &str =
    "chmod 755 .local/bin/gitoodo.upload && mv -f .local/bin/gitoodo.upload .local/bin/gitoodo";

/// PowerShell paths of the Windows install, below the home folder.
const PS_BIN: &str = r#"$b=Join-Path $HOME '.local\bin\gitoodo.exe'; $u="$b.upload"; "#;

/// Lets an idle satellite service take up the installed build (`gitoodo satellite
/// --restart-idle`, run with the installed binary); prints `restart=<word>`.
#[must_use]
pub fn restart_idle_command(shell: RemoteShell) -> String {
    shell.command(
        concat!(
            remote_executable!(),
            "[ -n \"$g\" ] || exit 127; exec \"$g\" satellite --restart-idle"
        ),
        &format!("{PS_BIN}& $b satellite --restart-idle"),
    )
}

/// What `gitoodo satellite --restart-idle` reported (pure): the word after `restart=`.
#[must_use]
pub fn parse_restart(output: &str) -> Option<&str> {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("restart="))
        .map(str::trim)
        .filter(|word| !word.is_empty())
}

/// The upload name on the satellite for `scp`.
#[must_use]
pub const fn remote_upload(shell: RemoteShell) -> &'static str {
    if shell.is_windows() {
        REMOTE_UPLOAD_WINDOWS
    } else {
        REMOTE_UPLOAD
    }
}

/// Creates the install folder.
#[must_use]
pub fn mkdir_command(shell: RemoteShell) -> String {
    shell.command(
        &format!("mkdir -p {REMOTE_BIN_DIR}"),
        "$ErrorActionPreference='Stop'; New-Item -ItemType Directory -Force -Path (Join-Path $HOME '.local\\bin') | Out-Null",
    )
}

/// Prints the SHA-256 of the upload (PowerShell prints it in capitals; the parser does not mind).
#[must_use]
pub fn checksum_command(shell: RemoteShell) -> String {
    shell.command(
        REMOTE_CHECKSUM,
        &format!(
            "$ErrorActionPreference='Stop'; {PS_BIN}(Get-FileHash -Algorithm SHA256 -LiteralPath $u).Hash"
        ),
    )
}

/// Makes the verified upload the installed binary. Windows cannot overwrite a running program but
/// can rename it: a running service keeps its file under a unique `gitoodo.exe.old-…` name; old
/// files are removed on each update once their service has ended.
/// The step fails on any real error (`Stop`); the closing `exit 0` keeps a skipped cleanup of
/// a still running old file from failing it, as PowerShell reports the last command's state.
#[must_use]
pub fn activate_command(shell: RemoteShell) -> String {
    shell.command(
        REMOTE_ACTIVATE,
        &format!(
            "$ErrorActionPreference='Stop'; {PS_BIN}{PS_CLEAN_OLD}\
if(Test-Path -LiteralPath $b){{Move-Item -Force -LiteralPath $b \
-Destination (\"$b.old-\" + [guid]::NewGuid().ToString('N'))}}; \
Move-Item -Force -LiteralPath $u -Destination $b; {PS_CLEAN_OLD}exit 0"
        ),
    )
}

/// Removes the replaced copies whose service has ended (a running one stays, silently).
const PS_CLEAN_OLD: &str = "Get-ChildItem -LiteralPath (Split-Path $b) -Filter 'gitoodo.exe.old*' \
-ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue; ";

/// Deletes a rejected upload.
#[must_use]
pub fn remove_upload_command(shell: RemoteShell) -> String {
    shell.command(
        &format!("rm -f {REMOTE_UPLOAD}"),
        &format!(
            "{PS_BIN}Remove-Item -Force -LiteralPath $u -ErrorAction SilentlyContinue; exit 0"
        ),
    )
}

/// PowerShell lines that set `$s` to the machine's system in the words of `uname -sm`
/// (`Windows x86_64`, `Windows aarch64`); the processor of the machine, not of a 32-bit shell.
pub const PS_SYSTEM: &str = "$a=$env:PROCESSOR_ARCHITEW6432; if(-not $a){$a=$env:PROCESSOR_ARCHITECTURE}; \
$m=switch($a){'AMD64'{'x86_64'} 'ARM64'{'aarch64'} default{$a}}; $s=\"Windows $m\"; ";

/// Prints the machine's system (`uname -sm`, see `satellite_host::remote_system`).
#[must_use]
pub fn system_command(shell: RemoteShell) -> String {
    shell.command(
        concat!(
            crate::satellite_host::remote_system!(),
            "printf '%s\\n' \"$s\""
        ),
        &format!("{PS_SYSTEM}$s"),
    )
}

/// Lower-case hex SHA-256.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// First word of `sha256sum`/`shasum` output, if it looks like a SHA-256.
#[must_use]
pub fn parse_checksum_output(output: &str) -> Option<String> {
    let word = output.split_whitespace().next()?.to_ascii_lowercase();
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
}

/// The binary of this build runs on the satellite only for the same OS and CPU. `uname` is the
/// satellite's `uname -sm` output.
#[must_use]
pub fn platform_matches(local_os: &str, local_arch: &str, uname: &str) -> bool {
    let mut words = uname.split_whitespace();
    let (Some(os), Some(arch)) = (words.next(), words.next()) else {
        return false;
    };
    let os_ok = matches!(
        (local_os, os),
        ("macos", "Darwin") | ("linux", "Linux") | ("windows", "Windows")
    );
    let arch_ok = matches!(
        (local_arch, arch),
        ("aarch64", "arm64" | "aarch64") | ("x86_64", "x86_64" | "amd64")
    );
    os_ok && arch_ok
}

/// Arguments for running `command` on the satellite (same sign-in and port as the bridge).
#[must_use]
pub fn ssh_exec_args(link: &Link, command: &str) -> Vec<String> {
    let mut args = link.common();
    args.extend(link.port_args("-p"));
    args.extend(["--".to_owned(), link.target.clone(), command.to_owned()]);
    args
}

/// Arguments for copying `local` to `remote` (relative to the login directory) on the satellite;
/// `scp` takes the port as `-P`.
#[must_use]
pub fn scp_args(local: &str, link: &Link, remote: &str) -> Vec<String> {
    let mut args = link.common();
    args.extend(link.port_args("-P"));
    args.extend([
        "--".to_owned(),
        local.to_owned(),
        format!("{}:{remote}", link.target),
    ]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1335: the check command keeps the stored port; without one ssh's own default applies.
    #[test]
    fn the_check_command_keeps_the_port() {
        let mut link = Link::key("me@box");
        assert_eq!(link.check_command(), "ssh me@box gitoodo --version");
        link.port = Some(2222);
        assert_eq!(link.check_command(), "ssh -p 2222 me@box gitoodo --version");
    }

    /// A satellite's worktree lies below its own home, never at a path of the main host, and
    /// reads the same on every system.
    #[test]
    fn satellite_worktrees_lie_below_its_own_home() {
        assert_eq!(
            worktree_path("~/gitoodo/worktrees", "o/app", 7),
            "~/gitoodo/worktrees/app/7"
        );
        assert_eq!(
            worktree_path(r"~\work\trees\", "o/app", 7),
            "~/work/trees/app/7"
        );
        for host_path in [
            "/Volumes/Fast/worktrees",
            r"C:\Users\me\worktrees",
            "wt",
            "",
        ] {
            assert_eq!(
                worktree_path(host_path, "o/app", 7),
                "~/gitoodo/worktrees/app/7",
                "{host_path}"
            );
        }
        assert_eq!(worktree_root("~"), "~");
        assert_eq!(
            worktree_path_for(
                "~/gitoodo/worktrees",
                "org/sub/app",
                crate::work_key::WorkItem::Issue(7)
            ),
            "~/gitoodo/worktrees/app/7"
        );
        assert_eq!(
            worktree_path_for(
                "~/gitoodo/worktrees",
                "org/sub/app",
                crate::work_key::WorkItem::Pull(7)
            ),
            "~/gitoodo/worktrees/app/pr-7"
        );
    }

    /// #958: a Windows satellite gets the same steps as encoded PowerShell, never `sh` syntax;
    /// a POSIX one keeps the plain commands.
    #[test]
    fn windows_satellites_get_powershell_commands() {
        let decode = |cmd: &str| {
            use base64::Engine as _;
            let b64 = cmd.rsplit(' ').next().unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap();
            let units: Vec<u16> = bytes
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        };
        let ps = RemoteShell::PowerShell;
        for cmd in [
            mkdir_command(ps),
            checksum_command(ps),
            activate_command(ps),
            remove_upload_command(ps),
            system_command(ps),
        ] {
            assert!(cmd.starts_with("powershell -NoProfile"), "{cmd}");
            assert!(!decode(&cmd).contains("2>/dev/null"));
        }
        assert!(decode(&checksum_command(ps)).contains("Get-FileHash"));
        assert!(decode(&activate_command(ps)).contains("$b.old-"));
        assert!(decode(&system_command(RemoteShell::Cmd)).contains("PROCESSOR_ARCHITECTURE"));
        assert_eq!(remote_upload(ps), ".local/bin/gitoodo.exe.upload");
        assert_eq!(
            bridge_command(RemoteShell::Cmd),
            [r".local\bin\gitoodo.exe", "satellite", "--stdio"]
        );
        let posix = RemoteShell::Posix;
        assert_eq!(mkdir_command(posix), "mkdir -p .local/bin");
        assert_eq!(checksum_command(posix), REMOTE_CHECKSUM);
        assert_eq!(activate_command(posix), REMOTE_ACTIVATE);
        assert_eq!(remote_upload(posix), REMOTE_UPLOAD);
        assert_eq!(bridge_command(posix).len(), 1);
        // PowerShell prints the hash in capitals.
        let hash = "AB".repeat(32);
        assert_eq!(parse_checksum_output(&hash), Some("ab".repeat(32)));
        assert!(platform_matches("windows", "x86_64", "Windows x86_64"));
        assert!(!platform_matches("windows", "x86_64", "Linux x86_64"));
    }

    #[test]
    fn version_table() {
        let cases = [
            ("0.9.1", "0.9.1", true),
            ("0.9.1", "0.9.0", false),
            ("0.9.1", "0.10.0", false),
            ("0.9.1", "garbage", false),
            ("0.9.1", "", false),
        ];
        for (l, r, ok) in cases {
            assert_eq!(
                compare_versions(l, r, "nas") == VersionCheck::Match,
                ok,
                "{l} vs {r}"
            );
        }
        let VersionCheck::Mismatch(m) = compare_versions("0.9.1", "0.9.0", "nas") else {
            panic!()
        };
        assert!(m.contains("ssh nas gitoodo --version"));
    }

    fn side<'a>(build: Option<&'a str>, os: &'a str, arch: Option<&'a str>) -> BuildSide<'a> {
        BuildSide {
            version: "0.1.0",
            build,
            os,
            arch,
            commit: None,
            protocol: None,
        }
    }

    /// The incident behind this check: a satellite on the same system kept an older dev build
    /// that reported the same version `0.1.0`.
    #[test]
    fn an_equal_version_with_another_build_is_outdated() {
        let build = "a".repeat(64);
        let local = side(Some(&build), "macos", Some("aarch64"));
        let same = side(Some(&build), "macos", Some("aarch64"));
        assert_eq!(compare_builds(&local, &same, "mbs"), BuildCheck::Current);
        let other = "b".repeat(64);
        let BuildCheck::OutdatedBuild(message) =
            compare_builds(&local, &side(Some(&other), "macos", Some("aarch64")), "mbs")
        else {
            panic!("another build on the same system is outdated");
        };
        assert!(message.starts_with(OUTDATED_BUILD), "{message}");
        assert!(message.contains("gitoodo 0.1.0"), "{message}");
        assert!(message.contains("bbbbbbbbbbbb"), "{message}");
        assert!(message.contains("by itself"), "{message}");
    }

    #[test]
    fn a_satellite_too_old_to_name_its_build_is_outdated() {
        let build = "a".repeat(64);
        let local = side(Some(&build), "linux", Some("x86_64"));
        let BuildCheck::OutdatedBuild(message) =
            compare_builds(&local, &side(None, "linux", None), "nas")
        else {
            panic!("no build next to a local one is outdated");
        };
        assert!(message.contains("does not name its build"), "{message}");
        // Without a local build (hash unavailable) only the version counts.
        let unknown = side(None, "linux", Some("x86_64"));
        assert_eq!(
            compare_builds(&unknown, &side(None, "linux", None), "nas"),
            BuildCheck::Current
        );
    }

    /// #1166: without this binary's checksum the commit is the fast hint; a known checksum
    /// stays binding, whatever the commits say.
    #[test]
    fn without_a_local_checksum_the_commit_decides() {
        let mine = "c".repeat(40);
        let theirs = "d".repeat(40);
        let with_commit = |build, commit| BuildSide {
            commit,
            ..side(build, "linux", Some("x86_64"))
        };
        let local = with_commit(None, Some(mine.as_str()));
        assert_eq!(
            compare_builds(&local, &with_commit(None, Some(&mine)), "nas"),
            BuildCheck::Current
        );
        for remote in [with_commit(None, Some(&theirs)), with_commit(None, None)] {
            assert!(
                matches!(
                    compare_builds(&local, &remote, "nas"),
                    BuildCheck::OutdatedBuild(m) if m.starts_with(OUTDATED_BUILD) && m.contains("by itself")
                ),
                "{remote:?}"
            );
        }
        let build = "a".repeat(64);
        let binding = with_commit(Some(&build), Some(&mine));
        assert_eq!(
            compare_builds(&binding, &with_commit(Some(&build), Some(&theirs)), "nas"),
            BuildCheck::Current
        );
    }

    /// Other systems get the release build of the same version: there the version decides.
    #[test]
    fn other_platforms_compare_versions_only() {
        let build = "a".repeat(64);
        let other = "b".repeat(64);
        let local = side(Some(&build), "macos", Some("aarch64"));
        for remote in [
            side(Some(&other), "linux", Some("x86_64")),
            side(None, "windows", Some("x86_64")),
            side(Some(&other), "macos", Some("x86_64")),
        ] {
            assert_eq!(
                compare_builds(&local, &remote, "box"),
                BuildCheck::Current,
                "{remote:?}"
            );
        }
        let newer = BuildSide {
            version: "0.2.0",
            ..side(Some(&build), "macos", Some("aarch64"))
        };
        assert!(matches!(
            compare_builds(&local, &newer, "box"),
            BuildCheck::OtherVersion(m) if m.contains("newer")
        ));
    }

    /// #1435, #1465: a worker machine on another system with the same version but another
    /// commit or another protocol gets no new worker until it was updated.
    #[test]
    fn other_platforms_compare_commits_and_protocols() {
        let mine = "c".repeat(40);
        let theirs = "d".repeat(40);
        let local = BuildSide {
            commit: Some(&mine),
            protocol: Some(1),
            ..side(Some("a"), "macos", Some("aarch64"))
        };
        let windows = |commit: Option<&'static str>, protocol: Option<u32>| BuildSide {
            commit,
            protocol,
            ..side(None, "windows", Some("x86_64"))
        };
        let same = BuildSide {
            commit: Some(&mine),
            protocol: Some(1),
            ..side(None, "windows", Some("x86_64"))
        };
        assert_eq!(compare_builds(&local, &same, "hp"), BuildCheck::Current);
        let behind = BuildSide {
            commit: Some(&theirs),
            ..same
        };
        let BuildCheck::OutdatedBuild(message) = compare_builds(&local, &behind, "hp") else {
            panic!("another commit on another system is outdated");
        };
        assert!(message.contains("dddddddddddd"), "{message}");
        assert!(message.starts_with(OUTDATED_BUILD), "{message}");
        assert!(message.contains("by itself"), "{message}");
        // An older satellite names neither: outdated as well.
        assert!(matches!(
            compare_builds(&local, &windows(None, None), "hp"),
            BuildCheck::OutdatedBuild(m) if m.contains("older source state")
        ));
        // Another protocol: no new worker until updated.
        assert!(matches!(
            compare_builds(&local, &windows(Some("x"), Some(2)), "hp"),
            BuildCheck::OutdatedBuild(m) if m.starts_with(OUTDATED_BUILD)
        ));
        // Without a commit here, only the version counts, as before.
        let unknown = BuildSide {
            commit: None,
            ..local
        };
        assert_eq!(
            compare_builds(&unknown, &windows(None, None), "hp"),
            BuildCheck::Current
        );
    }

    #[test]
    fn unknown_requests_are_refusals_of_an_older_build() {
        assert!(refused_as_unknown(
            "bad request: unknown variant `restart`, expected one of `hello`"
        ));
        assert!(refused_as_unknown(
            "the satellite does not handle this request"
        ));
        assert!(!refused_as_unknown("worktree: git fetch origin dev failed"));
    }

    #[test]
    fn unreachable_policy_table() {
        use LeaseAction::*;
        use LeaseState::*;
        let cases = [
            (true, true, Live, Renew),
            (true, true, Expired, Renew),
            (true, false, Live, Release),
            (false, false, Live, Keep),
            (false, true, Expired, Wait),
            (false, false, Abandoned, Release),
        ];
        for (reachable, listed, state, want) in cases {
            assert_eq!(
                lease_action(reachable, listed, state),
                want,
                "{reachable} {listed} {state:?}"
            );
        }
    }

    #[test]
    fn ssh_args_never_let_the_target_be_an_option() {
        let a = ssh_args(&Link::key("nas"));
        let dash = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[dash + 1], "nas");
        assert!(a.contains(&"BatchMode=yes".to_owned()));
    }

    #[test]
    fn install_helpers() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let h = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            parse_checksum_output(&format!("{h}  .local/bin/gitoodo.upload\n")),
            Some(h.to_owned())
        );
        assert_eq!(parse_checksum_output("sha256sum: no such file"), None);
        assert_eq!(parse_checksum_output(""), None);
        let cases = [
            ("macos", "aarch64", "Darwin arm64\n", true),
            ("linux", "x86_64", "Linux x86_64", true),
            ("linux", "aarch64", "Linux x86_64", false),
            ("macos", "x86_64", "Linux x86_64", false),
            ("linux", "x86_64", "", false),
        ];
        for (os, arch, uname, want) in cases {
            assert_eq!(
                platform_matches(os, arch, uname),
                want,
                "{os} {arch} {uname}"
            );
        }
        let a = scp_args("/x/gitoodo", &Link::key("me@box"), REMOTE_UPLOAD);
        assert_eq!(a[a.len() - 1], "me@box:.local/bin/gitoodo.upload");
        assert!(a.contains(&"--".to_owned()));
        let e = ssh_exec_args(&Link::key("box"), "uname -sm");
        assert_eq!(e[e.len() - 2..], ["box", "uname -sm"]);
    }

    fn password_link(port: Option<u16>) -> Link {
        Link {
            target: "me@box".into(),
            port,
            sign_in: SignIn::Password {
                helper: "/app/gitoodo".into(),
                account: "remote-password:box".into(),
            },
            shell: RemoteShell::Posix,
            extra: Vec::new(),
        }
    }

    fn has_pair(args: &[String], flag: &str, value: &str) -> bool {
        args.windows(2).any(|w| w[0] == flag && w[1] == value)
    }

    /// Contract: every connection kind carries the stored port and the sign-in of its machine.
    #[test]
    fn connection_arguments_per_sign_in() {
        let key = Link {
            port: Some(2222),
            ..Link::key("me@box")
        };
        let pw = password_link(Some(2222));
        let plain = Link::key("me@box");
        for link in [&key, &pw] {
            let bridge = ssh_args(link);
            assert!(has_pair(&bridge, "-p", "2222"), "{bridge:?}");
            assert!(has_pair(&ssh_exec_args(link, "true"), "-p", "2222"));
            assert!(has_pair(&scp_args("f", link, "r"), "-P", "2222"));
            let dash = bridge.iter().position(|x| x == "--").unwrap();
            assert_eq!(bridge[dash + 1], "me@box");
        }
        assert!(has_pair(&ssh_args(&key), "-o", "BatchMode=yes"));
        assert!(key.env().is_empty());
        for args in [
            ssh_args(&pw),
            ssh_exec_args(&pw, "x"),
            scp_args("f", &pw, "r"),
        ] {
            assert!(has_pair(&args, "-o", "BatchMode=no"));
            assert!(has_pair(&args, "-o", "PubkeyAuthentication=no"));
            assert!(has_pair(&args, "-o", "StrictHostKeyChecking=yes"));
        }
        assert!(!ssh_args(&plain).iter().any(|a| a == "-p"));
        assert!(!scp_args("f", &plain, "r").iter().any(|a| a == "-P"));
    }

    /// Contract: a password reaches ssh only through the helper and an account name.
    #[test]
    fn password_goes_through_the_helper_only() {
        let env = password_link(None).env();
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("SSH_ASKPASS"), Some("/app/gitoodo"));
        assert_eq!(get("SSH_ASKPASS_REQUIRE"), Some("force"));
        assert_eq!(
            get(crate::remote_machine::ASKPASS_ACCOUNT_ENV),
            Some("remote-password:box")
        );
        assert!(
            !ssh_args(&password_link(None))
                .join(" ")
                .contains("remote-password")
        );
    }
}
