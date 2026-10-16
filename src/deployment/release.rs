//! Immutable release directories and atomic `current` activation.

use crate::app::AppConfig;
use crate::deployment::artifact::ReleaseId;
use crate::error::{io_error, Result, RipuhError};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub id: ReleaseId,
    pub path: PathBuf,
    pub current: bool,
}

pub struct ReleaseStore;

impl ReleaseStore {
    pub fn releases_dir(app: &AppConfig) -> PathBuf { app.install_root.join("releases") }
    pub fn current_path(app: &AppConfig) -> PathBuf { app.install_root.join("current") }
    pub fn release_path(app: &AppConfig, release: &ReleaseId) -> PathBuf { Self::releases_dir(app).join(release.as_str()) }

    pub fn install_staged(app: &AppConfig, release: &ReleaseId, staged: &Path) -> Result<PathBuf> {
        let releases = Self::releases_dir(app);
        fs::create_dir_all(&releases).map_err(|e| io_error(&releases, e))?;
        let target = Self::release_path(app, release);
        if target.exists() { return Err(RipuhError::Validation(format!("release '{}' already exists for {}", release, app.name))); }
        fs::rename(staged, &target).map_err(|e| io_error(&target, e))?;
        Ok(target)
    }

    pub fn current_release(app: &AppConfig) -> Result<Option<ReleaseId>> {
        let current = Self::current_path(app);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if !meta.file_type().is_symlink() {
                    return Err(RipuhError::Validation(format!("'{}' exists but is not a RIPUH-managed symlink", current.display())));
                }
                let target = fs::read_link(&current).map_err(|e| io_error(&current, e))?;
                let name = target.file_name().and_then(|s| s.to_str()).ok_or_else(|| RipuhError::Validation(format!("current symlink target '{}' has no valid release name", target.display())))?;
                Ok(Some(ReleaseId::parse(name)?))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error(&current, e)),
        }
    }

    pub fn activate(app: &AppConfig, release: &ReleaseId) -> Result<()> {
        let target = Self::release_path(app, release);
        if !target.is_dir() { return Err(RipuhError::Validation(format!("release '{}' does not exist for {}", release, app.name))); }
        let current = Self::current_path(app);
        if let Ok(meta) = fs::symlink_metadata(&current) {
            if !meta.file_type().is_symlink() {
                return Err(RipuhError::Validation(format!("refusing to replace non-symlink current path '{}'", current.display())));
            }
        }
        atomic_symlink(&target, &current)
    }

    pub fn clear_current(app: &AppConfig) -> Result<()> {
        let current = Self::current_path(app);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => fs::remove_file(&current).map_err(|e| io_error(&current, e)),
            Ok(_) => Err(RipuhError::Validation(format!("refusing to remove non-symlink current path '{}'", current.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_error(&current, e)),
        }
    }

    pub fn list(app: &AppConfig) -> Result<Vec<ReleaseInfo>> {
        let current = Self::current_release(app)?;
        let releases = Self::releases_dir(app);
        let mut out = Vec::new();
        let entries = match fs::read_dir(&releases) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(io_error(&releases, e)),
        };
        for entry in entries {
            let entry = entry.map_err(RipuhError::PlainIo)?;
            if !entry.file_type().map_err(RipuhError::PlainIo)?.is_dir() { continue; }
            let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else { continue; };
            let Ok(id) = ReleaseId::parse(name) else { continue; };
            out.push(ReleaseInfo { current: current.as_ref() == Some(&id), path: entry.path(), id });
        }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(out)
    }

    pub fn prune(app: &AppConfig, additionally_protect: Option<&ReleaseId>) -> Result<Vec<ReleaseId>> {
        let current = Self::current_release(app)?;
        let mut releases = Self::list(app)?;
        let keep = app.keep_releases as usize;
        let mut retained_nonprotected = 0usize;
        let mut removed = Vec::new();
        for release in releases.drain(..) {
            let protected = current.as_ref() == Some(&release.id) || additionally_protect == Some(&release.id);
            if protected { continue; }
            if retained_nonprotected < keep.saturating_sub(current.is_some() as usize) {
                retained_nonprotected += 1;
                continue;
            }
            fs::remove_dir_all(&release.path).map_err(|e| io_error(&release.path, e))?;
            removed.push(release.id);
        }
        Ok(removed)
    }
}

#[cfg(unix)]
fn atomic_symlink(target: &Path, link: &Path) -> Result<()> {
    use std::os::unix::fs::symlink;
    let parent = link.parent().ok_or_else(|| RipuhError::Message(format!("link has no parent: {}", link.display())))?;
    fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    let temp = parent.join(format!(".current.next-{}", Uuid::new_v4()));
    symlink(target, &temp).map_err(|e| io_error(&temp, e))?;
    let result = fs::rename(&temp, link).map_err(|e| io_error(link, e));
    if result.is_err() { let _ = fs::remove_file(&temp); }
    result
}

#[cfg(not(unix))]
fn atomic_symlink(_target: &Path, _link: &Path) -> Result<()> {
    Err(RipuhError::UnsupportedPlatform("release activation currently requires Unix symlinks".to_owned()))
}
