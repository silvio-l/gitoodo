//! Win32 side of [`crate::create_private_pipe`].

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, PCWSTR, PWSTR};

fn io_err(e: windows::core::Error) -> io::Error {
    io::Error::other(e)
}

/// SDDL of a protected DACL that grants full access to `sid` and nobody else.
#[must_use]
pub fn sddl_for_sid(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

/// Closes the process token on every path out of [`current_user_sid`].
struct Token(HANDLE);

impl Drop for Token {
    fn drop(&mut self) {
        #[expect(unsafe_code, reason = "Win32 handle owned by this guard")]
        // SAFETY: the handle came from `OpenProcessToken` and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The SID (string form) of the user this process runs as.
fn current_user_sid() -> io::Result<String> {
    let mut handle = HANDLE::default();
    #[expect(unsafe_code, reason = "Win32 call with an out parameter")]
    // SAFETY: `handle` is a valid out pointer; the pseudo handle of the process needs no closing.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut handle).map_err(io_err)?;
    }
    let token = Token(handle);

    let mut needed = 0u32;
    #[expect(unsafe_code, reason = "size query of a Win32 call")]
    // SAFETY: a null buffer of length 0 only asks for the required size; the call fails with
    // "insufficient buffer", which is the expected outcome and ignored.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &raw mut needed) };
    if needed == 0 {
        return Err(io::Error::other("token information has no size"));
    }
    // u64 elements keep the buffer aligned for TOKEN_USER.
    let mut buffer = vec![0u64; usize::try_from(needed).unwrap_or(0).div_ceil(8)];
    #[expect(unsafe_code, reason = "Win32 call filling a caller-owned buffer")]
    // SAFETY: the buffer holds at least `needed` bytes.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            needed,
            &raw mut needed,
        )
        .map_err(io_err)?;
    }
    #[expect(unsafe_code, reason = "reads the TOKEN_USER the call just wrote")]
    // SAFETY: the buffer is aligned and was filled with a `TOKEN_USER` by the call above; the SID
    // it points to lives inside the same buffer.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };

    let mut text = PWSTR::null();
    #[expect(unsafe_code, reason = "Win32 call allocating the string")]
    // SAFETY: `sid` is valid (see above); the string is freed with `LocalFree` below.
    unsafe {
        ConvertSidToStringSidW(sid, &raw mut text).map_err(io_err)?;
    }
    #[expect(unsafe_code, reason = "reads and frees the string the call allocated")]
    // SAFETY: `text` is a NUL-terminated string allocated by the call above.
    let result = unsafe {
        let result = text.to_string().map_err(io::Error::other);
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        result
    };
    result
}

/// Creates one instance of the pipe `name` (`\\.\pipe\...`), openable only by the current user.
/// `first` makes the call fail when the pipe already exists (another dispatcher owns it).
///
/// # Errors
/// The user's SID cannot be read, the descriptor cannot be built or the pipe cannot be created.
pub fn create_private_pipe(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let sddl: Vec<u16> = sddl_for_sid(&current_user_sid()?)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    #[expect(unsafe_code, reason = "Win32 call allocating the descriptor")]
    // SAFETY: `sddl` is NUL-terminated and outlives the call; `descriptor` is a valid out
    // pointer. The descriptor is freed with `LocalFree` below.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &raw mut descriptor,
            None,
        )
        .map_err(io_err)?;
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    #[expect(
        unsafe_code,
        reason = "tokio takes the security attributes as a raw pointer"
    )]
    // SAFETY: `attributes` points to a valid descriptor and outlives the call; `CreateNamedPipe`
    // copies the descriptor.
    let pipe = unsafe {
        options.create_with_security_attributes_raw(name, (&raw mut attributes).cast::<c_void>())
    };
    #[expect(unsafe_code, reason = "frees the descriptor the conversion allocated")]
    // SAFETY: allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`, freed once.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    pipe
}

/// SDDL of a protected DACL for a file (`dir == false`) or a folder whose content inherits it:
/// full access for `sid`, nothing for anyone else, nothing inherited from the parent.
#[must_use]
pub fn file_sddl_for_sid(sid: &str, dir: bool) -> String {
    let inherit = if dir { "OICI" } else { "" };
    format!("D:P(A;{inherit};FA;;;{sid})")
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Replaces the DACL of `path` with one that only the current user passes and that inherits
/// nothing from the parent folder (the Windows counterpart of mode 0600/0700).
///
/// # Errors
/// The user's SID cannot be read or the DACL cannot be set; the error names no path.
pub fn protect_private_path(path: &Path, dir: bool) -> io::Result<()> {
    let sddl = wide(&file_sddl_for_sid(&current_user_sid()?, dir));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    #[expect(unsafe_code, reason = "Win32 call allocating the descriptor")]
    // SAFETY: `sddl` is NUL-terminated and outlives the call; `descriptor` is a valid out
    // pointer. The descriptor is freed with `LocalFree` below.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &raw mut descriptor,
            None,
        )
        .map_err(io_err)?;
    }
    let mut present = BOOL::default();
    let mut defaulted = BOOL::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    #[expect(
        unsafe_code,
        reason = "Win32 call reading the DACL out of the descriptor"
    )]
    // SAFETY: `descriptor` is valid; the out pointers are valid. `dacl` points into `descriptor`.
    let found = unsafe {
        GetSecurityDescriptorDacl(
            descriptor,
            &raw mut present,
            &raw mut dacl,
            &raw mut defaulted,
        )
    };
    let name = wide_path(path);
    let result = match found {
        Ok(()) if present.as_bool() && !dacl.is_null() => {
            #[expect(unsafe_code, reason = "Win32 call setting the DACL of a file")]
            // SAFETY: `name` is NUL-terminated; `dacl` lives inside `descriptor`, which is
            // freed only after the call.
            let status = unsafe {
                SetNamedSecurityInfoW(
                    PCWSTR(name.as_ptr()),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    Some(dacl.cast_const()),
                    None,
                )
            };
            status.ok().map_err(io_err)
        }
        Ok(()) => Err(io::Error::other("the descriptor holds no DACL")),
        Err(e) => Err(io_err(e)),
    };
    #[expect(unsafe_code, reason = "frees the descriptor the conversion allocated")]
    // SAFETY: allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`, freed once.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    result
}

/// The DACL of `path` in SDDL (`D:P(...)...`), to check what [`protect_private_path`] set.
///
/// # Errors
/// The security information cannot be read.
pub fn dacl_sddl(path: &Path) -> io::Result<String> {
    let name = wide_path(path);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    #[expect(unsafe_code, reason = "Win32 call allocating the descriptor")]
    // SAFETY: `name` is NUL-terminated; `descriptor` is a valid out pointer, freed below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(name.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &raw mut descriptor,
        )
    };
    status.ok().map_err(io_err)?;
    let mut text = PWSTR::null();
    #[expect(unsafe_code, reason = "Win32 call allocating the string")]
    // SAFETY: `descriptor` is valid; `text` is a valid out pointer, freed below.
    let converted = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
            None,
        )
    };
    #[expect(unsafe_code, reason = "reads and frees what the calls allocated")]
    // SAFETY: on success `text` is a NUL-terminated string from the conversion; both
    // allocations are freed exactly once.
    let result = unsafe {
        let result = converted
            .map_err(io_err)
            .and_then(|()| text.to_string().map_err(io::Error::other));
        if !text.is_null() {
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        }
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        result
    };
    result
}

/// Whether the DACL of `path` is protected (inherits nothing) and every entry allows only the
/// current user: what [`protect_private_path`] leaves on a file or folder.
///
/// # Errors
/// The security information or the user's SID cannot be read.
pub fn admits_only_current_user(path: &Path) -> io::Result<bool> {
    let sid = current_user_sid()?;
    Ok(only_sid_allowed(&dacl_sddl(path)?, &sid))
}

fn only_sid_allowed(sddl: &str, sid: &str) -> bool {
    let Some(rest) = sddl.strip_prefix("D:") else {
        return false;
    };
    let at = rest.find('(').unwrap_or(rest.len());
    let (flags, entries) = rest.split_at(at);
    let entries: Vec<&str> = entries
        .split(')')
        .filter(|e| !e.is_empty())
        .map(|e| e.trim_start_matches('('))
        .collect();
    flags.contains('P')
        && !entries.is_empty()
        && entries
            .iter()
            .all(|e| e.starts_with("A;") && e.rsplit(';').next() == Some(sid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_protected_dacl_of_the_one_sid_counts_as_private() {
        let sid = "S-1-5-21-1";
        assert!(only_sid_allowed("D:PAI(A;OICI;FA;;;S-1-5-21-1)", sid));
        assert!(only_sid_allowed("D:P(A;;FA;;;S-1-5-21-1)", sid));
        assert!(!only_sid_allowed("D:AI(A;ID;FA;;;S-1-5-21-1)", sid));
        assert!(!only_sid_allowed(
            "D:P(A;;FA;;;S-1-5-21-1)(A;;FA;;;SY)",
            sid
        ));
        assert!(!only_sid_allowed("D:P(D;;FA;;;S-1-5-21-1)", sid));
        assert!(!only_sid_allowed("D:P", sid));
    }

    #[test]
    fn dacl_names_one_sid_and_blocks_inheritance() {
        assert_eq!(sddl_for_sid("S-1-5-21-1"), "D:P(A;;GA;;;S-1-5-21-1)");
        assert_eq!(
            file_sddl_for_sid("S-1-5-21-1", true),
            "D:P(A;OICI;FA;;;S-1-5-21-1)"
        );
        assert_eq!(
            file_sddl_for_sid("S-1-5-21-1", false),
            "D:P(A;;FA;;;S-1-5-21-1)"
        );
    }

    #[test]
    fn a_protected_file_admits_only_the_current_user() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secret.json");
        std::fs::write(&file, b"x").unwrap();
        // Flags (`P` protected, `AI` auto-inherited) and the entries of a DACL in SDDL.
        let split = |path: &Path| {
            let sddl = dacl_sddl(path).unwrap();
            let at = sddl.find('(').unwrap_or(sddl.len());
            (sddl[2..at].to_owned(), sddl[at..].to_owned())
        };
        assert!(!split(&file).0.contains('P'), "temp files inherit");
        protect_private_path(dir.path(), true).unwrap();
        protect_private_path(&file, false).unwrap();
        let sid = current_user_sid().unwrap();
        for (path, inherit) in [(dir.path(), "OICI"), (file.as_path(), "")] {
            let (flags, entries) = split(path);
            assert!(flags.contains('P'));
            assert_eq!(entries, format!("(A;{inherit};FA;;;{sid})"));
        }
        // A file created later in the protected folder takes the same single entry.
        let later = dir.path().join("later.json");
        std::fs::write(&later, b"y").unwrap();
        assert_eq!(split(&later).1, format!("(A;ID;FA;;;{sid})"));
        assert!(admits_only_current_user(&file).unwrap());
        assert!(!admits_only_current_user(&later).unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), b"x");
    }

    #[tokio::test]
    async fn pipe_is_created_once_and_serves_the_current_user() {
        let name = format!(r"\\.\pipe\gitoodo-test-{}", std::process::id());
        let server = create_private_pipe(&name, true).unwrap();
        assert!(create_private_pipe(&name, true).is_err());
        let client = tokio::net::windows::named_pipe::ClientOptions::new()
            .open(&name)
            .unwrap();
        server.connect().await.unwrap();
        drop(client);
    }
}
