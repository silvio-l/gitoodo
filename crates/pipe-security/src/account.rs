//! The name of the account this process runs as, asked of the system itself.

use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::PWSTR;

/// The account this process runs as (`GetUserNameW`), the name `USERNAME` normally carries.
/// An agent CLI may hand its commands an environment without `USERNAME`; the per-user pipe
/// names are still found this way. `None` when the call fails.
#[must_use]
pub fn account_name() -> Option<String> {
    // UNLEN + 1: the longest account name with its terminating NUL.
    let mut len = 257u32;
    let mut buffer = vec![0u16; 257];
    #[expect(unsafe_code, reason = "Win32 call filling a caller-owned buffer")]
    // SAFETY: `buffer` holds `len` UTF-16 units; the call writes at most that many, the NUL
    // included, and sets `len` to the units written.
    unsafe { GetUserNameW(Some(PWSTR(buffer.as_mut_ptr())), &raw mut len) }.ok()?;
    let used = usize::try_from(len).ok()?.saturating_sub(1);
    String::from_utf16(buffer.get(..used)?)
        .ok()
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_system_names_the_account_this_process_runs_as() {
        let name = super::account_name().expect("the account name");
        assert!(!name.is_empty());
        assert!(!name.contains('\0'));
        if let Ok(env) = std::env::var("USERNAME") {
            assert!(env.eq_ignore_ascii_case(&name), "{env} vs {name}");
        }
    }
}
