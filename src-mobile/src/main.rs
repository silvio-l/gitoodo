// The phone app runs from its iOS and Android projects (`lib.rs`); this binary exists because a
// Tauri crate needs one and lets the workspace lint and check the crate on a computer.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    match gitoodo_mobile_lib::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            report(&err);
            std::process::ExitCode::FAILURE
        }
    }
}

#[expect(clippy::print_stderr, reason = "the only channel without a window")]
fn report(err: &tauri::Error) {
    eprintln!("start failed: {err}");
}
