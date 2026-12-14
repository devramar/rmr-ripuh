//! Private, short-lived workstation configuration drafts.
use super::paths::{DevPaths, secure_dir, secure_file};
use crate::error::{Result, RipuhError};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct ConfigDraft {
    directory: PathBuf,
    path: PathBuf,
}

impl ConfigDraft {
    pub fn create(bytes: &[u8]) -> Result<Self> {
        Self::create_named(bytes, "app.toml")
    }

    pub fn create_environment() -> Result<Self> {
        Self::create_named(
            b"# Optional initial service environment (KEY=VALUE, one per line).\n",
            "app.env",
        )
    }

    fn create_named(bytes: &[u8], filename: &str) -> Result<Self> {
        let paths = DevPaths::production()?;
        paths.ensure()?;
        let directory = paths.root.join(format!("draft-{}", uuid::Uuid::new_v4()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&directory)?;
        let path = directory.join(filename);
        let draft = Self { directory, path };
        secure_dir(&draft.directory)?;
        fs::write(&draft.path, bytes)?;
        secure_file(&draft.path)?;
        Ok(draft)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open_editor(&self) -> Result<()> {
        let editor = std::env::var_os("VISUAL")
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var_os("EDITOR").filter(|s| !s.is_empty()))
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    "notepad.exe".into()
                } else {
                    "vi".into()
                }
            });
        // Prefer a literal executable path; otherwise support common values such
        // as `code --wait`. No shell interpolation or execution of draft contents.
        let mut command = if Path::new(&editor).is_file() {
            Command::new(&editor)
        } else {
            let value = editor.to_string_lossy();
            let mut words = value.split_whitespace();
            let program = words
                .next()
                .ok_or_else(|| RipuhError::Validation("editor is empty".into()))?;
            let mut command = Command::new(program);
            command.args(words);
            command
        };
        let status = command.arg(&self.path).status()?;
        if !status.success() {
            return Err(RipuhError::Message(format!(
                "editor exited unsuccessfully ({status}); no service changes made"
            )));
        }
        Ok(())
    }
}

impl Drop for ConfigDraft {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.directory) {
            eprintln!(
                "warning: could not remove local service draft {}: {error}",
                self.directory.display()
            );
        }
    }
}
