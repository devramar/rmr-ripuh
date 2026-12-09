//! Immutable release directories and shared atomic activation.

use crate::app::AppConfig;
use crate::deployment::artifact::ReleaseId;
use crate::error::{Result, RipuhError, io_error};
use std::fs;
use std::path::{Path, PathBuf};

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
        super::activation::marker(&app.install_root)
    }

    pub fn release_path(app: &AppConfig, release: &ReleaseId) -> PathBuf {
        Self::releases_dir(app).join(release.as_str())
    }

    pub fn install_staged(app: &AppConfig, release: &ReleaseId, staged: &Path) -> Result<PathBuf> {
        let releases = Self::releases_dir(app);
        super::activation::validate_component(release.as_str())?;
        super::activation::check_ordinary(&releases)?;
        super::activation::check_ordinary(staged)?;
        fs::create_dir_all(&releases).map_err(|error| io_error(&releases, error))?;
        for entry in fs::read_dir(&releases)? {
            if entry?
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(release.as_str())
            {
                return Err(RipuhError::Validation(format!(
                    "release '{release}' already exists or aliases another release"
                )));
            }
        }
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

    pub fn current_release(app: &AppConfig) -> Result<Option<ReleaseId>> {
        super::activation::current(&app.install_root)
    }

    pub fn activate(app: &AppConfig, release: &ReleaseId) -> Result<()> {
        #[cfg(windows)]
        {
            let target = super::activation::installed(&app.install_root, release)?;
            crate::platform::windows::administration::ordinary_tree(&target)?;
        }
        super::activation::activate(&app.install_root, release)
    }

    pub fn clear_current(app: &AppConfig) -> Result<()> {
        super::activation::clear(&app.install_root)
    }

    /// Both native launchers resolve the marker at each start. Never fall back to
    /// an unversioned directory, even after a failed first deployment.
    pub fn launch_directory(app: &AppConfig) -> Result<PathBuf> {
        let id = Self::current_release(app)?.ok_or_else(|| {
            RipuhError::Message(format!(
                "{} has no active release; deploy an artifact first",
                app.name
            ))
        })?;
        super::activation::installed(&app.install_root, &id)
    }

    pub fn list(app: &AppConfig) -> Result<Vec<ReleaseInfo>> {
        let current = Self::current_release(app)?;
        let releases = Self::releases_dir(app);
        let mut out = Vec::new();
        super::activation::check_ordinary(&releases)?;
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
            super::activation::validate_component(id.as_str())?;
            super::activation::check_ordinary(&entry.path())?;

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
        let pins = super::selection::SelectionPins::load(app)?;
        let mut releases = Self::list(app)?;
        let keep = app.keep_releases as usize;
        let mut retained_nonprotected = 0usize;
        let mut removed = Vec::new();

        for release in releases.drain(..) {
            let protected = current.as_ref() == Some(&release.id)
                || additionally_protect == Some(&release.id)
                || pins.protects(&release.id);
            if protected {
                continue;
            }

            if retained_nonprotected < keep.saturating_sub(current.is_some() as usize) {
                retained_nonprotected += 1;
                continue;
            }

            #[cfg(windows)]
            crate::platform::windows::administration::ordinary_tree(&release.path)?;
            fs::remove_dir_all(&release.path).map_err(|error| io_error(&release.path, error))?;
            if let Err(error) = super::execution::forget(app, &release.id) {
                eprintln!("warning: unable to remove execution summary: {error}");
            }
            removed.push(release.id);
        }

        Ok(removed)
    }
}
