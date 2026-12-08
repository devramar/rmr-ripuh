//! Advisory operation serialization on trusted paths. Keep lock files stable across
//! contenders; acquiring the same path is non-blocking and conflicts are errors.

use crate::error::{Result, io_error};
use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

/// Kernel-backed advisory lock. The lock is released automatically if the process dies.
pub struct FileLock {
    file: File,
    path: PathBuf,
}

impl FileLock {
    pub fn acquire(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let parent = path.parent().ok_or_else(|| {
            crate::RipuhError::Message(format!("lock path has no parent: {}", path.display()))
        })?;
        fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| io_error(&path, e))?;
        FileExt::try_lock_exclusive(&file).map_err(|e| io_error(&path, e))?;
        Ok(Self { file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // Explicitly select fs2 rather than the newer std::fs::File method.
        let _ = FileExt::unlock(&self.file);
    }
}
