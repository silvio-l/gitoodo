//! The AppKit calls behind the bookmark functions.

use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{
    NSData, NSString, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};
use std::path::{Path, PathBuf};

/// Why a bookmark could not be created or used (no paths, no secrets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The folder does not exist or the system refused the bookmark.
    Create,
    /// The bookmark is broken or no longer valid.
    Resolve,
    /// The system refused access to the bookmarked folder.
    Denied,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Create => "bookmark could not be created",
            Self::Resolve => "bookmark could not be resolved",
            Self::Denied => "access to the folder was denied",
        })
    }
}

impl std::error::Error for Error {}

/// Creates a security-scoped bookmark for a folder the user has just picked (the open panel
/// grants the access this needs).
///
/// # Errors
/// The folder cannot be bookmarked.
pub fn create(folder: &Path) -> Result<Vec<u8>, Error> {
    let path = NSString::from_str(&folder.to_string_lossy());
    let url = NSURL::fileURLWithPath_isDirectory(&path, true);
    let data = url
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope,
            None,
            None,
        )
        .map_err(|_| Error::Create)?;
    Ok(data.to_vec())
}

/// Access to a bookmarked folder; it ends when the value is dropped.
#[derive(Debug)]
pub struct Access {
    url: Retained<NSURL>,
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: balances the successful `startAccessingSecurityScopedResource` in `resolve`;
        // `url` is the same object and the call has no other preconditions.
        #[expect(unsafe_code, reason = "AppKit binding marks the call unsafe")]
        unsafe {
            self.url.stopAccessingSecurityScopedResource();
        }
    }
}

/// A resolved bookmark: the folder, the held access and whether the bookmark should be renewed.
#[derive(Debug)]
pub struct Resolved {
    pub path: PathBuf,
    pub access: Access,
    /// The system found the bookmark outdated but still usable; store a fresh one.
    pub stale: bool,
}

/// Resolves bookmark bytes and starts the access.
///
/// # Errors
/// The bookmark is unusable (the caller asks the user again) or access is denied.
pub fn resolve(bookmark: &[u8]) -> Result<Resolved, Error> {
    let data = NSData::with_bytes(bookmark);
    let mut stale = Bool::NO;
    // SAFETY: `stale` is a valid, writable `Bool` that outlives the call.
    #[expect(unsafe_code, reason = "out-pointer parameter of the AppKit binding")]
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::WithSecurityScope,
            None,
            &raw mut stale,
        )
    }
    .map_err(|_| Error::Resolve)?;
    let path = url
        .path()
        .map(|p| PathBuf::from(p.to_string()))
        .ok_or(Error::Resolve)?;
    // SAFETY: plain message send on a valid URL; `Access` stops the access again on drop.
    #[expect(unsafe_code, reason = "AppKit binding marks the call unsafe")]
    let started = unsafe { url.startAccessingSecurityScopedResource() };
    if !started {
        return Err(Error::Denied);
    }
    Ok(Resolved {
        path,
        access: Access { url },
        stale: stale.as_bool(),
    })
}
