use crate::error::{io_error, Result};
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
            .open(&path)
            .map_err(|e| io_error(&path, e))?;
        file.try_lock_exclusive().map_err(|e| io_error(&path, e))?;
        Ok(Self { file, path })
    }

    pub fn path(&self) -> &Path { &self.path }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
