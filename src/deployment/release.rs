//! Immutable release directories and platform-native atomic activation.

use crate::app::AppConfig;
use crate::deployment::artifact::ReleaseId;
use crate::error::{io_error, Result, RipuhError};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub id: ReleaseId,
    pub path: PathBuf,
    pub current: bool,
}

pub struct ReleaseStore;

impl ReleaseStore {
    pub fn releases_dir(app: &AppConfig) -> PathBuf {
        app.install_root.join("releases")
    }

    pub fn current_path(app: &AppConfig) -> PathBuf {
        app.install_root.join("current")
    }

    pub fn release_path(app: &AppConfig, release: &ReleaseId) -> PathBuf {
        Self::releases_dir(app).join(release.as_str())
    }

    pub fn install_staged(
        app: &AppConfig,
        release: &ReleaseId,
        staged: &Path,
    ) -> Result<PathBuf> {
        let releases = Self::releases_dir(app);
        #[cfg(windows)]
        {
            super::windows_release::validate_component(release.as_str())?;
            crate::platform::windows::administration::ordinary_path(&releases)?;
            crate::platform::windows::administration::ordinary_path(staged)?;
            for entry in fs::read_dir(&releases)? {
                if entry?.file_name().to_string_lossy().eq_ignore_ascii_case(release.as_str()) {
                    return Err(RipuhError::Validation(format!("release '{release}' already exists or aliases another release")));
                }
            }
        }
        fs::create_dir_all(&releases).map_err(|error| io_error(&releases, error))?;
        let target = Self::release_path(app, release);
        if target.exists() {
            return Err(RipuhError::Validation(format!(
                "release '{release}' already exists for {}",
                app.name
            )));
        }

        fs::rename(staged, &target).map_err(|error| io_error(&target, error))?;
        Ok(target)
    }

    #[cfg(not(windows))]
    pub fn current_release(app: &AppConfig) -> Result<Option<ReleaseId>> {
        let current = Self::current_path(app);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if !metadata.file_type().is_symlink() {
                    return Err(RipuhError::Validation(format!(
                        "'{}' exists but is not a RIPUH-managed symlink",
                        current.display()
                    )));
                }

                let target = fs::read_link(&current).map_err(|error| io_error(&current, error))?;
                let name = target
                    .file_name()
                    .and_then(|value| value.to_str())
                    .ok_or_else(|| {
                        RipuhError::Validation(format!(
                            "current symlink target '{}' has no valid release name",
                            target.display()
                        ))
                    })?;
                Ok(Some(ReleaseId::parse(name)?))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(&current, error)),
        }
    }

    #[cfg(not(windows))]
    pub fn activate(app: &AppConfig, release: &ReleaseId) -> Result<()> {
        let target = Self::release_path(app, release);
        if !target.is_dir() {
            return Err(RipuhError::Validation(format!(
                "release '{release}' does not exist for {}",
                app.name
            )));
        }

        let current = Self::current_path(app);
        if let Ok(metadata) = fs::symlink_metadata(&current) {
            if !metadata.file_type().is_symlink() {
                return Err(RipuhError::Validation(format!(
                    "refusing to replace non-symlink current path '{}'",
                    current.display()
                )));
            }
        }

        atomic_symlink(&target, &current)
    }

    #[cfg(not(windows))]
    pub fn clear_current(app: &AppConfig) -> Result<()> {
        let current = Self::current_path(app);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                fs::remove_file(&current).map_err(|error| io_error(&current, error))
            }
            Ok(_) => Err(RipuhError::Validation(format!(
                "refusing to remove non-symlink current path '{}'",
                current.display()
            ))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(&current, error)),
        }
    }

    #[cfg(windows)]
    pub fn current_release(app: &AppConfig) -> Result<Option<ReleaseId>> {
        super::windows_release::current(&app.install_root)
    }

    #[cfg(windows)]
    pub fn activate(app: &AppConfig, release: &ReleaseId) -> Result<()> {
        let target = super::windows_release::installed(&app.install_root, release)?;
        crate::platform::windows::administration::ordinary_tree(&target)?;
        super::windows_release::activate(&app.install_root, release)
    }

    #[cfg(windows)]
    pub fn clear_current(app: &AppConfig) -> Result<()> {
        super::windows_release::clear(&app.install_root)
    }

    pub fn list(app: &AppConfig) -> Result<Vec<ReleaseInfo>> {
        let current = Self::current_release(app)?;
        let releases = Self::releases_dir(app);
        let mut out = Vec::new();
        #[cfg(windows)]
        crate::platform::windows::administration::ordinary_path(&releases)?;
        let entries = match fs::read_dir(&releases) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(error) => return Err(io_error(&releases, error)),
        };

        for entry in entries {
            let entry = entry.map_err(RipuhError::PlainIo)?;
            if !entry.file_type().map_err(RipuhError::PlainIo)?.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
                continue;
            };
            let Ok(id) = ReleaseId::parse(name) else {
                continue;
            };
            #[cfg(windows)]
            {
                super::windows_release::validate_component(id.as_str())?;
                crate::platform::windows::administration::ordinary_path(&entry.path())?;
            }

            out.push(ReleaseInfo {
                current: current.as_ref() == Some(&id),
                path: entry.path(),
                id,
            });
        }

        out.sort_by(|left, right| right.id.cmp(&left.id));
        Ok(out)
    }

    pub fn prune(
        app: &AppConfig,
        additionally_protect: Option<&ReleaseId>,
    ) -> Result<Vec<ReleaseId>> {
        let current = Self::current_release(app)?;
        let mut releases = Self::list(app)?;
        let keep = app.keep_releases as usize;
        let mut retained_nonprotected = 0usize;
        let mut removed = Vec::new();

        for release in releases.drain(..) {
            let protected = current.as_ref() == Some(&release.id)
                || additionally_protect == Some(&release.id);
            if protected {
                continue;
            }

            if retained_nonprotected < keep.saturating_sub(current.is_some() as usize) {
                retained_nonprotected += 1;
                continue;
            }

            #[cfg(windows)]
            crate::platform::windows::administration::ordinary_tree(&release.path)?;
            fs::remove_dir_all(&release.path)
                .map_err(|error| io_error(&release.path, error))?;
            removed.push(release.id);
        }

        Ok(removed)
    }
}

#[cfg(unix)]
fn atomic_symlink(target: &Path, link: &Path) -> Result<()> {
    use std::os::unix::fs::symlink;

    let parent = link.parent().ok_or_else(|| {
        RipuhError::Message(format!("link has no parent: {}", link.display()))
    })?;
    fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;

    let temporary = parent.join(format!(".current.next-{}", Uuid::new_v4()));
    symlink(target, &temporary).map_err(|error| io_error(&temporary, error))?;

    let result = fs::rename(&temporary, link).map_err(|error| io_error(link, error));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(not(any(unix, windows)))]
fn atomic_symlink(_target: &Path, _link: &Path) -> Result<()> {
    Err(RipuhError::UnsupportedPlatform(
        "release activation currently requires Unix symlinks".to_owned(),
    ))
}
