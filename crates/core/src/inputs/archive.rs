//! Inputs on their way to a worker machine, over the satellite connection the repository copy
//! uses ([`crate::satellite_copy`]).
//!
//! [`Request::InputsReceive`] names the worktree, the size and the SHA-256 of one archive; the
//! archive follows as [`CopyChunk`] lines. The archive is an 8-byte big-endian length, a JSON
//! list of `{dest, size}` and the files' bytes in that order. The worker machine checks size and
//! checksum, every `dest` ([`super::valid_dest`]) and the sizes, and keeps the files in its
//! staging folder ([`super::staging_dir`]) until the worktree exists.

use super::{MAX_FILES, MAX_TOTAL_BYTES, Resolved};
use crate::dispatcher_rpc::{Reply, Request};
use crate::satellite_copy::{CHUNK_BYTES, CopyChunk, CopyError, MAX_CHUNK_LINE};
use crate::service_rpc::{read_message, write_message};
use serde::{Deserialize, Serialize};
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

/// One chunk on its way; a stalled transfer ends.
const CHUNK_TIMEOUT: Duration = Duration::from_secs(120);
/// Unpacking after the last chunk.
const APPLY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Largest file list of one archive.
const MAX_MANIFEST: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Listed {
    dest: String,
    size: u64,
    /// One of the repository's checkout files ([`crate::checkout_files`]); older builds ignore
    /// it and place the file like an input.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    checkout: bool,
}

/// A packed archive in a temporary file.
pub struct Packed {
    pub file: tempfile::NamedTempFile,
    pub size: u64,
    pub sha256: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Packs `resolved` (blocking). A file that changed size since it was resolved is packed with the
/// bytes it has now, cut or padded to nothing: it is left out.
///
/// # Errors
/// A file that cannot be read, or the temporary file.
pub fn pack(resolved: &Resolved) -> std::io::Result<Packed> {
    use sha2::{Digest, Sha256};
    let mut listed = Vec::new();
    let mut sources = Vec::new();
    for entry in &resolved.entries {
        let Ok(meta) = std::fs::metadata(&entry.source) else {
            continue;
        };
        if !meta.is_file() || !super::valid_dest(&entry.dest) {
            continue;
        }
        listed.push(Listed {
            dest: entry.dest.clone(),
            size: meta.len(),
            checkout: resolved.checkout.contains(&entry.dest),
        });
        sources.push(entry.source.clone());
    }
    let manifest = serde_json::to_vec(&listed).map_err(std::io::Error::other)?;
    let mut file = tempfile::Builder::new()
        .prefix(".gitoodo-inputs-")
        .tempfile()?;
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut put = |file: &mut tempfile::NamedTempFile, bytes: &[u8]| -> std::io::Result<()> {
        hasher.update(bytes);
        size += bytes.len() as u64;
        file.write_all(bytes)
    };
    put(&mut file, &(manifest.len() as u64).to_be_bytes())?;
    put(&mut file, &manifest)?;
    let mut buf = vec![0_u8; 256 * 1024];
    for (item, source) in listed.iter().zip(&sources) {
        let mut reader = std::fs::File::open(source)?.take(item.size);
        let mut left = item.size;
        while left > 0 {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                // Shorter now than listed: pad, so the archive stays readable.
                let pad = vec![0_u8; usize::try_from(left.min(buf.len() as u64)).unwrap_or(0)];
                put(&mut file, &pad)?;
                left -= pad.len() as u64;
                continue;
            }
            put(&mut file, &buf[..n])?;
            left -= n as u64;
        }
    }
    file.flush()?;
    Ok(Packed {
        file,
        size,
        sha256: hex(&hasher.finalize()),
    })
}

/// Sends `packed` for the worktree `cwd` (as the satellite names it, `~/…`) and waits until the
/// worker machine has staged it.
///
/// # Errors
/// `Outdated` for a build without inputs, `Refused` with the machine's reason, `Failed` on the
/// connection.
pub async fn send<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    cwd: &str,
    packed: &Packed,
) -> Result<(), CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    use base64::Engine as _;
    let lost = |e: std::io::Error| CopyError::Failed(format!("satellite connection: {e}"));
    let header = Request::InputsReceive {
        cwd: cwd.to_owned(),
        size: packed.size,
        sha256: packed.sha256.clone(),
    };
    write_message(writer, &header).await.map_err(lost)?;
    let mut file = std::fs::File::open(packed.file.path())
        .map_err(|e| CopyError::Failed(format!("cannot read the inputs: {e}")))?;
    let mut buf = vec![0_u8; CHUNK_BYTES];
    loop {
        let mut filled = 0;
        while filled < buf.len() {
            match file.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => return Err(CopyError::Failed(format!("cannot read the inputs: {e}"))),
            }
        }
        if filled == 0 {
            break;
        }
        let chunk = CopyChunk {
            data: base64::engine::general_purpose::STANDARD.encode(&buf[..filled]),
        };
        tokio::time::timeout(CHUNK_TIMEOUT, write_message(writer, &chunk))
            .await
            .map_err(|_| CopyError::Failed("the worker machine stopped reading".into()))?
            .map_err(lost)?;
    }
    match crate::satellite_copy::receive_reply(reader, APPLY_TIMEOUT).await? {
        Reply::Ok => Ok(()),
        Reply::Error { message } if crate::satellite_copy::outdated(&message) => {
            Err(CopyError::Outdated)
        }
        Reply::Error { message } => Err(CopyError::Refused(message)),
        _ => Err(CopyError::Failed(
            "the worker machine sent an unexpected answer".into(),
        )),
    }
}

/// Reads an archive of `size` bytes with checksum `sha256` from `reader` and unpacks it into
/// `staging` (replacing what was staged there). Returns the number of files. `Err` is a readable
/// reason starting with `inputs:`; the connection must then be closed, as unread chunks may
/// follow.
///
/// # Errors
/// A bad offer, a broken or oversized transfer, or a file that cannot be written.
pub async fn receive<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    staging: &Path,
    size: u64,
    sha256: &str,
) -> Result<usize, String> {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    if !(8..=MAX_TOTAL_BYTES + MAX_MANIFEST + 8).contains(&size) {
        return Err("inputs: the announced size is out of range".into());
    }
    let parent = staging
        .parent()
        .ok_or_else(|| "inputs: no staging folder".to_owned())?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("inputs: cannot create the staging folder: {e}"))?;
    let mut file = tempfile::Builder::new()
        .prefix(".receiving-")
        .tempfile_in(parent)
        .map_err(|e| format!("inputs: cannot store the inputs: {e}"))?;
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    while received < size {
        let read = read_message::<CopyChunk, _>(reader, MAX_CHUNK_LINE);
        let chunk = match tokio::time::timeout(CHUNK_TIMEOUT, read).await {
            Err(_) => return Err("inputs: the transfer stalled".into()),
            Ok(Err(e)) => return Err(format!("inputs: broken transfer: {e}")),
            Ok(Ok(None)) => return Err("inputs: the transfer ended early".into()),
            Ok(Ok(Some(chunk))) => chunk,
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(chunk.data)
            .map_err(|_| "inputs: arrived damaged (not base64)".to_owned())?;
        received += bytes.len() as u64;
        if bytes.is_empty() || received > size {
            return Err("inputs: larger than announced".into());
        }
        hasher.update(&bytes);
        file.write_all(&bytes)
            .map_err(|e| format!("inputs: cannot store the inputs: {e}"))?;
    }
    file.flush()
        .map_err(|e| format!("inputs: cannot store the inputs: {e}"))?;
    if !hex(&hasher.finalize()).eq_ignore_ascii_case(sha256) {
        return Err("inputs: arrived damaged (checksum mismatch)".into());
    }
    let staging = staging.to_path_buf();
    tokio::task::spawn_blocking(move || unpack(file.path(), &staging))
        .await
        .map_err(|e| format!("inputs: {e}"))?
}

/// Unpacks the archive at `archive` into `staging` (blocking), replacing what was there.
///
/// # Errors
/// A malformed archive, a forbidden path, or a file that cannot be written.
pub fn unpack(archive: &Path, staging: &Path) -> Result<usize, String> {
    let bad = |what: &str| format!("inputs: {what}");
    let mut file = std::fs::File::open(archive).map_err(|e| bad(&e.to_string()))?;
    let total = file.metadata().map_err(|e| bad(&e.to_string()))?.len();
    let mut len = [0_u8; 8];
    file.read_exact(&mut len)
        .map_err(|_| bad("the archive is cut off"))?;
    let len = u64::from_be_bytes(len);
    if len > MAX_MANIFEST || len + 8 > total {
        return Err(bad("the file list is out of range"));
    }
    let mut manifest = vec![0_u8; usize::try_from(len).map_err(|_| bad("file list too large"))?];
    file.read_exact(&mut manifest)
        .map_err(|_| bad("the archive is cut off"))?;
    let listed: Vec<Listed> =
        serde_json::from_slice(&manifest).map_err(|_| bad("the file list is unreadable"))?;
    if listed.len() > MAX_FILES {
        return Err(bad("too many files"));
    }
    let sum = listed
        .iter()
        .try_fold(0_u64, |acc, l| acc.checked_add(l.size));
    if sum != Some(total - 8 - len) || sum > Some(MAX_TOTAL_BYTES) {
        return Err(bad("the sizes do not add up"));
    }
    let mut seen = std::collections::BTreeSet::new();
    if let Some(bad_dest) = listed
        .iter()
        .find(|l| !super::valid_dest(&l.dest) || !seen.insert(l.dest.as_str()))
    {
        return Err(bad(&format!("refused path {:?}", bad_dest.dest)));
    }
    if staging.exists() {
        std::fs::remove_dir_all(staging).map_err(|e| bad(&e.to_string()))?;
    }
    std::fs::create_dir_all(staging).map_err(|e| bad(&e.to_string()))?;
    let checkout: Vec<&str> = listed
        .iter()
        .filter(|l| l.checkout)
        .map(|l| l.dest.as_str())
        .collect();
    let list = super::checkout_list(staging);
    if checkout.is_empty() {
        let _ = std::fs::remove_file(&list);
    } else {
        std::fs::write(&list, format!("{}\n", checkout.join("\n")))
            .map_err(|e| bad(&e.to_string()))?;
    }
    for item in &listed {
        let to = staging.join(&item.dest);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| bad(&e.to_string()))?;
        }
        // Only the user reads them (#2542): a released credential file must not land readable
        // for every account of the worker machine.
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(&to).map_err(|e| bad(&e.to_string()))?;
        let copied = std::io::copy(&mut (&mut file).take(item.size), &mut out)
            .map_err(|e| bad(&e.to_string()))?;
        if copied != item.size {
            return Err(bad("the archive is cut off"));
        }
    }
    Ok(listed.len())
}
