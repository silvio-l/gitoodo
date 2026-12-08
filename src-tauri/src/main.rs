// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    // Started by `ssh` as password helper for a remote machine (#429): answer and exit.
    if let Some(code) = gitoodo_lib::askpass() {
        return code;
    }
    match gitoodo_lib::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            report_startup_error(&err);
            std::process::ExitCode::FAILURE
        }
    }
}

/// Startup failures go to stderr once as well; `startup_failure` has logged them and shown the
/// native dialog already when `setup` failed.
#[expect(
    clippy::print_stderr,
    reason = "the only channel before the window exists"
)]
fn report_startup_error(err: &tauri::Error) {
    eprintln!("startup failed: {err}");
}
