//! macOS: run Gitoodo in the signed-in user's desktop (Aqua) session when it is started from an
//! SSH session. Only there is the login keychain unlocked and do privacy approvals (Accessibility,
//! Screen Recording) apply to the process that workers actually run under. `launchctl bootstrap
//! gui/<uid>` is allowed for one's own user, so no administrator rights and no OS prompt are
//! bypassed: the person at that computer still approves every permission there.
//!
//! Secrets (the setup payload) pass only through a FIFO in a private temporary folder, never
//! through a file on disk. Other platforms report the session as already usable.
use std::path::Path;
use std::time::Duration;

/// Set for processes started this way, so they never try to move again.
pub const MARK_ENV: &str = "GITOODO_GUI_SESSION";

/// The launchd label of the persistent satellite service in the desktop session.
#[must_use]
pub fn satellite_label() -> String {
    format!("{}.satellite", crate::paths::IDENTIFIER)
}

/// The program the satellite service of this computer runs (the first `ProgramArguments` entry
/// of `satellite.plist` in `state_dir`), while launchd still knows that job; `None` on a
/// computer without a satellite service (#1160). Workers sent here by another computer run under
/// this program, so macOS files their desktop grants under it, not under the app's helper.
#[must_use]
pub fn satellite_program(state_dir: &Path) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let text = std::fs::read_to_string(state_dir.join("satellite.plist")).ok()?;
        let program = plist_program(&text)?;
        imp::known(&satellite_label()).then_some(program)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = state_dir;
        None
    }
}

/// The program of a property list [`plist`] wrote (pure).
#[must_use]
pub fn plist_program(text: &str) -> Option<std::path::PathBuf> {
    let rest = text.split("<key>ProgramArguments</key>").nth(1)?;
    let rest = rest.trim_start().strip_prefix("<array>")?.trim_start();
    let value = rest.strip_prefix("<string>")?.split("</string>").next()?;
    let value = value
        .replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&");
    (!value.is_empty()).then(|| std::path::PathBuf::from(value))
}

/// Whether this process should hand its work to the desktop session: macOS, started outside it
/// (SSH), and a person is signed in at the computer.
#[must_use]
pub fn needed() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os(MARK_ENV).is_none() && !in_aqua() && imp::domain_ready()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Whether this process already runs in the desktop session.
#[cfg(target_os = "macos")]
fn in_aqua() -> bool {
    std::process::Command::new("/bin/launchctl")
        .arg("managername")
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "Aqua")
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The launchd property list for one job.
#[must_use]
pub fn plist(
    label: &str,
    program: &Path,
    args: &[String],
    stdin: &Path,
    stdout: &Path,
    keep_group: bool,
) -> String {
    let mut arguments = format!("<string>{}</string>", xml(&program.to_string_lossy()));
    for arg in args {
        arguments.push_str(&format!("<string>{}</string>", xml(arg)));
    }
    let path = std::env::var("PATH").unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\
<key>Label</key><string>{}</string>\
<key>ProgramArguments</key><array>{arguments}</array>\
<key>EnvironmentVariables</key><dict><key>{MARK_ENV}</key><string>1</string><key>PATH</key><string>{}</string></dict>\
<key>StandardInPath</key><string>{}</string>\
<key>StandardOutPath</key><string>{}</string>\
<key>StandardErrorPath</key><string>/dev/null</string>\
<key>RunAtLoad</key><true/><key>KeepAlive</key><false/>\
<key>ProcessType</key><string>Interactive</string>\
{}</dict></plist>\n",
        xml(label),
        xml(&path),
        xml(&stdin.to_string_lossy()),
        xml(&stdout.to_string_lossy()),
        if keep_group {
            "<key>AbandonProcessGroup</key><true/>"
        } else {
            ""
        },
    )
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Duration, Path, plist};
    use std::io::{Read as _, Write as _};
    use std::process::{Command, Stdio};

    fn uid() -> u32 {
        nix::unistd::getuid().as_raw()
    }

    fn launchctl(args: &[&str]) -> Option<std::process::Output> {
        Command::new("/bin/launchctl")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()
    }

    pub(super) fn domain_ready() -> bool {
        launchctl(&["print", &format!("gui/{}", uid())]).is_some_and(|o| o.status.success())
    }

    /// Whether launchd knows the job in the desktop session.
    pub(super) fn known(label: &str) -> bool {
        state(label).is_some()
    }

    /// `(running, last exit code)` of a job.
    fn state(label: &str) -> Option<(bool, Option<i32>)> {
        let out = launchctl(&["print", &format!("gui/{}/{label}", uid())])?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let running = text.lines().any(|l| l.trim() == "state = running");
        let code = text.lines().find_map(|l| {
            l.trim()
                .strip_prefix("last exit code = ")
                .and_then(|v| v.split_whitespace().next()?.parse().ok())
        });
        Some((running, code))
    }

    pub(super) fn run(
        program: &Path,
        args: &[String],
        input: Option<&[u8]>,
        timeout: Duration,
    ) -> std::io::Result<(i32, Vec<u8>)> {
        let dir = tempfile::Builder::new().prefix("gitoodo-gui-").tempdir()?;
        let fifo = dir.path().join("in");
        let stdin = if input.is_some() {
            nix::unistd::mkfifo(
                &fifo,
                nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
            )
            .map_err(std::io::Error::other)?;
            fifo.clone()
        } else {
            "/dev/null".into()
        };
        let stdout = dir.path().join("out");
        std::fs::File::create(&stdout)?;
        let label = format!(
            "{}.run.{}",
            crate::paths::IDENTIFIER,
            dir.path()
                .file_name()
                .map(|n| n
                    .to_string_lossy()
                    .replace(|c: char| !c.is_ascii_alphanumeric(), ""))
                .unwrap_or_default()
        );
        let list = dir.path().join("job.plist");
        std::fs::write(&list, plist(&label, program, args, &stdin, &stdout, false))?;
        let domain = format!("gui/{}", uid());
        let boot = launchctl(&["bootstrap", &domain, &list.to_string_lossy()])
            .ok_or_else(|| std::io::Error::other("launchctl unavailable"))?;
        if !boot.status.success() {
            return Err(std::io::Error::other("cannot start in the desktop session"));
        }
        let writer = input.map(|bytes| {
            let bytes = zeroize::Zeroizing::new(bytes.to_vec());
            let fifo = fifo.clone();
            std::thread::spawn(move || {
                if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&fifo) {
                    let _ = f.write_all(&bytes);
                }
            })
        });
        let deadline = std::time::Instant::now() + timeout;
        let mut code = None;
        let mut started = false;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
            match state(&label) {
                Some((true, _)) => started = true,
                Some((false, Some(c))) => {
                    code = Some(c);
                    break;
                }
                Some((false, None)) if started => break,
                _ => {}
            }
        }
        let _ = launchctl(&["bootout", &format!("{domain}/{label}")]);
        if let Some(writer) = writer {
            // Unblock the writer if the job never opened its input.
            if !writer.is_finished() {
                let _ = std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags_nonblock()
                    .open(&fifo);
            }
            let _ = writer.join();
        }
        let mut out = Vec::new();
        std::fs::File::open(&stdout)?
            .take(4 * 1024 * 1024)
            .read_to_end(&mut out)?;
        match code {
            Some(code) => Ok((code, out)),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the desktop session did not finish in time",
            )),
        }
    }

    trait NonBlock {
        fn custom_flags_nonblock(&mut self) -> &mut Self;
    }
    impl NonBlock for std::fs::OpenOptions {
        fn custom_flags_nonblock(&mut self) -> &mut Self {
            use std::os::unix::fs::OpenOptionsExt as _;
            self.custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
        }
    }

    pub(super) fn start_satellite(
        program: &Path,
        args: &[String],
        state_dir: &Path,
    ) -> std::io::Result<()> {
        let label = super::satellite_label();
        let domain = format!("gui/{}", uid());
        let list = state_dir.join("satellite.plist");
        if let Some((running, _)) = state(&label) {
            if running {
                return Ok(());
            }
            // A job written for another command line (before the starter, #1657) is replaced.
            let mut wanted = vec![program.to_string_lossy().into_owned()];
            wanted.extend(args.iter().cloned());
            let same = std::fs::read_to_string(&list)
                .ok()
                .and_then(|text| super::plist_command(&text))
                .is_some_and(|line| line == wanted);
            if same {
                let kick = launchctl(&["kickstart", &format!("{domain}/{label}")]);
                if kick.is_some_and(|o| o.status.success()) {
                    return Ok(());
                }
            }
            let _ = launchctl(&["bootout", &format!("{domain}/{label}")]);
        }
        std::fs::create_dir_all(state_dir)?;
        std::fs::write(
            &list,
            plist(
                &label,
                program,
                args,
                Path::new("/dev/null"),
                Path::new("/dev/null"),
                true,
            ),
        )?;
        let boot = launchctl(&["bootstrap", &domain, &list.to_string_lossy()])
            .ok_or_else(|| std::io::Error::other("launchctl unavailable"))?;
        if boot.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                "cannot start the satellite in the desktop session",
            ))
        }
    }
}

/// Runs `program args` once in the desktop session, with `input` on its stdin, and returns its
/// exit code and stdout (at most 4 MiB).
///
/// # Errors
/// Not macOS, no desktop session, or the job did not finish within `timeout`.
pub fn run(
    program: &Path,
    args: &[String],
    input: Option<&[u8]>,
    timeout: Duration,
) -> std::io::Result<(i32, Vec<u8>)> {
    #[cfg(target_os = "macos")]
    {
        let (program, args) = through_launcher(program, args);
        imp::run(&program, &args, input, timeout)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (program, args, input, timeout);
        Err(std::io::Error::other("only on macOS"))
    }
}

/// A job for the satellite's starter (#1657) runs this program's command under it, so macOS
/// checks the starter's grants and the command is this build's, not the frozen copy's.
#[cfg(target_os = "macos")]
fn through_launcher(program: &Path, args: &[String]) -> (std::path::PathBuf, Vec<String>) {
    let here = std::env::current_exe().ok();
    match here {
        Some(here) if crate::service_launcher::is_launcher(program) && here != program => {
            crate::service_launcher::wrap(program, &here, args)
        }
        _ => (program.to_path_buf(), args.to_vec()),
    }
}

/// Starts (or wakes) the satellite service as a job of the desktop session; its property list
/// lives in Gitoodo's state folder, so nothing starts at login on its own. The job runs
/// `program satellite` through the fixed starter (#1657) when one can be made, so its desktop
/// grants survive updates of `program`; a job written for another command line is replaced
/// while it does not run.
///
/// # Errors
/// Not macOS or launchd refused the job.
pub fn start_satellite(program: &Path, state_dir: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let satellite = ["satellite".to_owned()];
        let (job, args) = match crate::service_launcher::ensure(program) {
            Ok(launcher) => crate::service_launcher::wrap(&launcher, program, &satellite),
            Err(err) => {
                tracing::warn!(
                    event = "service_launcher.unavailable",
                    "the satellite starts without its fixed starter: {err}"
                );
                (program.to_path_buf(), satellite.to_vec())
            }
        };
        imp::start_satellite(&job, &args, state_dir)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (program, state_dir);
        Err(std::io::Error::other("only on macOS"))
    }
}

/// The command line (program and arguments) of a property list [`plist`] wrote (pure).
#[must_use]
pub fn plist_command(text: &str) -> Option<Vec<String>> {
    let rest = text.split("<key>ProgramArguments</key>").nth(1)?;
    let array = rest
        .trim_start()
        .strip_prefix("<array>")?
        .split("</array>")
        .next()?;
    let values: Vec<String> = array
        .split("<string>")
        .skip(1)
        .filter_map(|part| part.split("</string>").next())
        .map(|value| {
            value
                .replace("&quot;", "\"")
                .replace("&gt;", ">")
                .replace("&lt;", "<")
                .replace("&amp;", "&")
        })
        .collect();
    (!values.is_empty()).then_some(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_read_back_from_the_written_list() {
        let list = plist(
            "de.example.satellite",
            Path::new("/Users/a&b/.local/bin/gitoodo"),
            &["satellite".into()],
            Path::new("/dev/null"),
            Path::new("/dev/null"),
            true,
        );
        assert_eq!(
            plist_program(&list),
            Some(std::path::PathBuf::from("/Users/a&b/.local/bin/gitoodo"))
        );
        assert_eq!(plist_program("<plist></plist>"), None);
    }

    #[test]
    fn the_command_line_is_read_back_to_tell_an_older_job() {
        let line = crate::service_launcher::wrap(
            Path::new("/S/abc/Gitoodo Service"),
            Path::new("/Users/a&b/.local/bin/gitoodo"),
            &["satellite".into()],
        );
        let list = plist(
            "de.example.satellite",
            &line.0,
            &line.1,
            Path::new("/dev/null"),
            Path::new("/dev/null"),
            true,
        );
        assert_eq!(
            plist_command(&list).unwrap(),
            [
                "/S/abc/Gitoodo Service",
                "launch",
                "--",
                "/Users/a&b/.local/bin/gitoodo",
                "satellite"
            ]
        );
        assert_eq!(
            plist_program(&list),
            Some(std::path::PathBuf::from("/S/abc/Gitoodo Service"))
        );
        assert_eq!(plist_command("<plist></plist>"), None);
    }

    #[test]
    fn plist_escapes_arguments_and_marks_the_job() {
        let list = plist(
            "de.example.run.x",
            Path::new("/Users/a b/.local/bin/gitoodo"),
            &["desktop".into(), "type".into(), "<&\"x\">".into()],
            Path::new("/dev/null"),
            Path::new("/tmp/out"),
            false,
        );
        assert!(list.contains("<string>&lt;&amp;&quot;x&quot;&gt;</string>"));
        assert!(list.contains(&format!("<key>{MARK_ENV}</key><string>1</string>")));
        assert!(!list.contains("AbandonProcessGroup"));
    }
}
