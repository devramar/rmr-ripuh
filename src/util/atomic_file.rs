//! Same-filesystem atomic replacement helper for trusted configuration/state files.

use crate::error::{Result, io_error};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Publishes a complete file using a sibling temporary file. The caller owns the
/// trusted parent and any higher-level lock. This is not a multi-file durable transaction.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let parent = path.parent().ok_or_else(|| {
        crate::RipuhError::Message(format!("path has no parent: {}", path.display()))
    })?;
    fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;

    let file_name = path.file_name().and_then(|s| s.to_str()).ok_or_else(|| {
        crate::RipuhError::Message(format!("invalid filename: {}", path.display()))
    })?;

    let temp = parent.join(format!(".{file_name}.tmp-{}", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)
            .map_err(|e| io_error(&temp, e))?;
        file.write_all(bytes).map_err(|e| io_error(&temp, e))?;
        file.sync_all().map_err(|e| io_error(&temp, e))?;
        set_mode(&temp, mode)?;
        fs::rename(&temp, path).map_err(|e| io_error(path, e))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let permissions = fs::Permissions::from_mode(mode);
    fs::set_permissions(path, permissions).map_err(|e| io_error(path, e))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}
