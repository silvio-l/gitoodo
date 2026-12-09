//! Ctrl+C (SIGINT) at the entry of the Unix command line (#2887).
//!
//! Token-carrying git runs in a process group of its own
//! ([`gitoodo_core::token_git`]), which the terminal's signal does not reach. A thread of its own
//! waits for the signal, so it is handled while the command itself waits synchronously.

use signal_hook::consts::SIGINT;

/// Ends running git on SIGINT. With `stops_itself` the command has its own orderly stop and
/// goes on to it; otherwise the process then ends by SIGINT, as without this handler.
pub(crate) fn watch(stops_itself: bool) {
    let mut signals = match signal_hook::iterator::Signals::new([SIGINT]) {
        Ok(signals) => signals,
        Err(e) => {
            crate::err(&format!("gitoodo: cannot watch for Ctrl+C: {e}"));
            return;
        }
    };
    let waiting = std::thread::Builder::new()
        .name("interrupt".into())
        .spawn(move || {
            for _ in signals.forever() {
                let held = gitoodo_core::token_git::end_running_git();
                if !stops_itself {
                    // Does not return for SIGINT; `held` stays until the process is gone.
                    let _ = signal_hook::low_level::emulate_default_handler(SIGINT);
                    std::process::exit(128 + SIGINT);
                }
                drop(held);
            }
        });
    if let Err(e) = waiting {
        // The signals are dropped with the closure; Ctrl+C is then ignored by this process.
        crate::err(&format!("gitoodo: cannot watch for Ctrl+C: {e}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    //! The test starts itself as a second process which watches like the entry point does and
    //! then waits synchronously on a git whose forge never answers.

    use gitoodo_core::secrets::Token;
    use gitoodo_core::token_git::{Scratch, run_blocking};
    use std::io::Read as _;
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::process::{Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    const URL_ENV: &str = "GITOODO_TEST_INTERRUPT_URL";
    const STOPS_ENV: &str = "GITOODO_TEST_INTERRUPT_STOPS_ITSELF";
    const WAIT: Duration = Duration::from_secs(20);

    /// The second process; does nothing in a normal test run.
    #[test]
    fn interrupted_process() {
        let Ok(url) = std::env::var(URL_ENV) else {
            return;
        };
        super::watch(std::env::var_os(STOPS_ENV).is_some());
        let token = Token::new("interrupt-test-token");
        let scratch = Scratch::new(&url, None).unwrap();
        let args = ["ls-remote".to_owned(), url];
        let askpass = std::env::current_exe().unwrap();
        let command = scratch.command(&args, ("bot", &token, &askpass)).unwrap();
        assert!(run_blocking(command, &token, None).is_err());
    }

    /// Sends SIGINT to the second process's group once git has asked the forge; returns how it
    /// ended, after git's connection closed.
    fn interrupt(stops_itself: bool) -> ExitStatus {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/r.git", listener.local_addr().unwrap());
        let (sender, events) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            assert!(stream.read(&mut request).unwrap() > 0);
            sender.send(()).unwrap();
            while stream.read(&mut request).is_ok_and(|n| n > 0) {}
            sender.send(()).unwrap();
        });
        let state = tempfile::tempdir().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "interrupt::tests::interrupted_process"])
            .env(URL_ENV, url)
            .env("GITOODO_STATE_DIR", state.path())
            // As in a terminal: this group gets the signal, git's own group does not.
            .process_group(0)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if stops_itself {
            command.env(STOPS_ENV, "1");
        }
        let mut child = command.spawn().unwrap();
        events.recv_timeout(WAIT).expect("git never asked");
        let group = nix::unistd::Pid::from_raw(i32::try_from(child.id()).unwrap());
        nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGINT).unwrap();
        events
            .recv_timeout(WAIT)
            .expect("git kept its connection after Ctrl+C");
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the process did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn ctrl_c_ends_git_and_the_command_ends_by_sigint() {
        assert_eq!(interrupt(false).signal(), Some(signal_hook::consts::SIGINT));
    }

    #[test]
    fn ctrl_c_ends_git_and_a_service_goes_on_to_its_own_stop() {
        assert!(interrupt(true).success());
    }
}
