//! File-opening helpers for untrusted filesystem ingress.
//!
//! The deployment upload area is writable by the `deploy` account while the updater
//! later consumes files as root. Path validation alone is not enough: a writable path
//! may be replaced by a symlink between checks. These helpers open the final component
//! with `O_NOFOLLOW` on Unix and validate the already-open descriptor as a regular file.

use crate::error::{Result, RipuhError, io_error};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[cfg(unix)]
pub fn open_regular_nofollow(path: &Path) -> Result<File> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;

    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| io_error(path, e))?;

    let metadata = file.metadata().map_err(|e| io_error(path, e))?;
    if !metadata.is_file() {
        return Err(RipuhError::Validation(format!(
            "ingress path is not a regular file: {}",
            path.display()
        )));
    }
    Ok(file)
}

#[cfg(not(unix))]
pub fn open_regular_nofollow(path: &Path) -> Result<File> {
    Err(RipuhError::UnsupportedPlatform(format!(
        "secure no-follow ingress open is not implemented on this platform: {}",
        path.display()
    )))
}

pub fn read_text_nofollow_limited(path: &Path, max_bytes: usize) -> Result<String> {
    let mut file = open_regular_nofollow(path)?;
    let mut bytes = Vec::with_capacity(max_bytes.min(4096));
    let mut limited = (&mut file).take(max_bytes as u64 + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|e| io_error(path, e))?;
    if bytes.len() > max_bytes {
        return Err(RipuhError::Validation(format!(
            "ingress text file exceeds {max_bytes} byte limit: {}",
            path.display()
        )));
    }
    String::from_utf8(bytes).map_err(|_| {
        RipuhError::Validation(format!(
            "ingress text file is not UTF-8: {}",
            path.display()
        ))
    })
}
