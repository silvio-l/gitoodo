//! Taking secrets out of the process environment (all platforms).

/// Removes every environment variable whose name starts with `prefix` and returns them.
///
/// A headless service gets its forge tokens as `GITOODO_TOKEN_*` from the service manager. Left
/// in the environment, every child the service starts (git in a worker's checkout, hooks there)
/// would inherit them; taken out at start, they live in the process memory only.
///
/// Call it first thing in `main`, before any thread exists: changing the environment while
/// another thread reads it is undefined behaviour, which is why `remove_var` is `unsafe`.
#[must_use]
pub fn take_prefixed_at_start(prefix: &str) -> Vec<(String, String)> {
    let found: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os()
        .filter(|(key, _)| key.to_str().is_some_and(|key| key.starts_with(prefix)))
        .collect();
    let mut taken = Vec::new();
    for (name, value) in found {
        #[expect(
            unsafe_code,
            reason = "called at the start of main, before any thread can read the environment"
        )]
        unsafe {
            std::env::remove_var(&name);
        }
        if let (Ok(name), Ok(value)) = (name.into_string(), value.into_string()) {
            taken.push((name, value));
        }
    }
    taken
}
