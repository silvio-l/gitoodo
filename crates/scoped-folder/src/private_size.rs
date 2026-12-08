//! The bytes only this file holds on an APFS volume (`ATTR_CMNEXT_PRIVATESIZE`), for the disk
//! cleanup's honest accounting: a clone shares its blocks with the original, so removing it
//! frees nothing, and a plain size would claim it does (the browser's code-signing clones in the
//! temp folder look like tens of gigabytes and free none).

use std::ffi::{CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

/// `struct attrlist` of `<sys/attr.h>`.
#[repr(C)]
struct AttrList {
    bitmapcount: u16,
    reserved: u16,
    commonattr: u32,
    volattr: u32,
    dirattr: u32,
    fileattr: u32,
    forkattr: u32,
}

const ATTR_BIT_MAP_COUNT: u16 = 5;
const ATTR_CMN_RETURNED_ATTRS: u32 = 0x8000_0000;
/// In `forkattr` together with `FSOPT_ATTR_CMN_EXTENDED`.
const ATTR_CMNEXT_PRIVATESIZE: u32 = 0x0000_0008;
const FSOPT_NOFOLLOW: u32 = 0x0000_0001;
const FSOPT_ATTR_CMN_EXTENDED: u32 = 0x0000_0020;

/// Answer buffer: `u32` length, `attribute_set_t` (five `u32`), then the `off_t`.
#[repr(C, align(8))]
struct Answer([u8; 64]);

#[expect(unsafe_code, reason = "getattrlist of libc has no safe binding")]
unsafe extern "C" {
    fn getattrlist(
        path: *const c_char,
        list: *mut AttrList,
        buf: *mut c_void,
        size: usize,
        options: u32,
    ) -> c_int;
}

/// The private size of the file at `path` (links are not followed); `None` when the volume does
/// not report one (not APFS, a folder, an error).
#[must_use]
pub fn of(path: &Path) -> Option<u64> {
    let name = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut list = AttrList {
        bitmapcount: ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: ATTR_CMN_RETURNED_ATTRS,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: ATTR_CMNEXT_PRIVATESIZE,
    };
    let mut answer = Answer([0; 64]);
    // SAFETY: `name` is a NUL-terminated path, `list` a valid `attrlist`, and the buffer is
    // 64 writable bytes whose size is passed along; the call writes nothing beyond it.
    #[expect(unsafe_code, reason = "getattrlist has no safe binding")]
    let done = unsafe {
        getattrlist(
            name.as_ptr(),
            &raw mut list,
            answer.0.as_mut_ptr().cast(),
            answer.0.len(),
            FSOPT_NOFOLLOW | FSOPT_ATTR_CMN_EXTENDED,
        )
    };
    if done != 0 {
        return None;
    }
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_ne_bytes(
            answer.0.get(at..at + 4)?.try_into().ok()?,
        ))
    };
    // The fork word of the returned set says whether the size is there.
    if word(20)? & ATTR_CMNEXT_PRIVATESIZE == 0 {
        return None;
    }
    let size = i64::from_ne_bytes(answer.0.get(24..32)?.try_into().ok()?);
    u64::try_from(size).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_reports_its_private_size_and_a_clone_shares_it() {
        let dir = std::env::temp_dir().join(format!("gitoodo-private-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("data");
        std::fs::write(&file, vec![7_u8; 256 * 1024]).unwrap();
        let Some(own) = of(&file) else {
            // Not APFS (a CI volume): nothing to compare.
            std::fs::remove_dir_all(&dir).unwrap();
            return;
        };
        assert!(own >= 256 * 1024, "{own}");
        // `cp -c` clones on APFS: the clone holds no block of its own.
        let clone = dir.join("clone");
        let made = std::process::Command::new("cp")
            .arg("-c")
            .arg(&file)
            .arg(&clone)
            .status()
            .is_ok_and(|s| s.success());
        if made {
            assert_eq!(of(&clone), Some(0));
        }
        assert_eq!(of(&dir.join("missing")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
