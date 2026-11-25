//! Manual deployment through a private, ticketed spool. The operator opens their own source
//! file; LocalSystem receives only a validated basename and ticket, never a source path.
use super::{administration, broker, protocol::Operation, scm::WindowsServiceManager};
use crate::app::{AppConfig, AppName, AppRegistry};
use crate::config::RipuhPaths;
use crate::deployment::{ArtifactName, DeploymentEngine, HttpHealthChecker, NoopDeploymentEvents, ReleaseId, ReleaseStore, parse_checksum, windows_release};
use crate::deployment::artifact::MAX_ARCHIVE_BYTES;
use crate::error::{Result, RipuhError};
use crate::util::command::ProcessCommandRunner;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use uuid::Uuid;

fn spool(paths: &RipuhPaths, ticket: Uuid) -> PathBuf {
    paths.staging_dir.join("manual").join(ticket.to_string())
}

/// Existing W2 applications may still run their manually staged directory until migrated.
/// Once a managed layout exists, no marker means no active release (never fall back).
pub fn launch_directory(app: &AppConfig) -> Result<PathBuf> {
    if let Some(id) = ReleaseStore::current_release(app)? {
        return windows_release::installed(&app.install_root, &id);
    }
    let releases = ReleaseStore::releases_dir(app);
    administration::ordinary_path(&releases)?;
    if releases.exists() {
        return Err(RipuhError::Message(format!("{} has no active release; deploy an artifact first", app.name)));
    }
    let legacy = app.working_directory();
    administration::ordinary_path(&legacy)?;
    Ok(legacy)
}

pub fn submit(paths: &RipuhPaths, app: &AppName, archive: &Path, checksum: &str) -> Result<()> {
    let name = ArtifactName::from_archive_path(archive)?;
    if &name.app != app || name.runtime != crate::deployment::host_runtime() {
        return Err(RipuhError::Validation("artifact application or runtime does not match this Windows host".into()));
    }
    windows_release::validate_component(name.release.as_str())?;
    let checksum = parse_checksum(checksum)?;
    let source = File::open(archive)?;
    if !source.metadata()?.is_file() || source.metadata()?.len() > MAX_ARCHIVE_BYTES {
        return Err(RipuhError::Validation("artifact must be a regular file within the archive size limit".into()));
    }
    let ticket = Uuid::new_v4();
    let dir = spool(paths, ticket);
    administration::ordinary_path(&dir)?;
    fs::create_dir(&dir)?;
    let staged = dir.join(name.archive_filename());
    let copied = (|| -> Result<()> {
        let mut out = OpenOptions::new().write(true).create_new(true).open(&staged)?;
        if io::copy(&mut source.take(MAX_ARCHIVE_BYTES + 1), &mut out)? > MAX_ARCHIVE_BYTES {
            return Err(RipuhError::Validation("artifact exceeds archive size limit".into()));
        }
        out.sync_all()?;
        Ok(())
    })();
    if let Err(error) = copied {
        let _ = fs::remove_file(&staged);
        let _ = fs::remove_dir(&dir);
        return Err(error);
    }
    // Do not delete on a transport failure: the operation may still be executing.
    broker::request(paths, Operation::Deploy { app: app.to_string(), artifact: name.base(), checksum, ticket })
}

pub fn deploy(paths: &RipuhPaths, app: &AppName, artifact: &str, checksum: &str, ticket: Uuid) -> Result<()> {
    let name = ArtifactName::parse_base(artifact)?;
    if &name.app != app || name.runtime != crate::deployment::host_runtime() {
        return Err(RipuhError::Validation("artifact application or runtime mismatch".into()));
    }
    windows_release::validate_component(name.release.as_str())?;
    let checksum = parse_checksum(checksum)?;
    let dir = spool(paths, ticket);
    let archive = dir.join(name.archive_filename());
    administration::ordinary_path(&archive)?;
    if !fs::symlink_metadata(&archive)?.is_file() {
        return Err(RipuhError::Validation("staged artifact must be a regular file".into()));
    }
    let result = with_engine(paths, app, true, |engine| engine.deploy(app, &name, &archive, &checksum).map(|_| ()));
    // Only delete this exact archive, never recursively delete a caller-selected directory.
    let _ = fs::remove_file(&archive);
    let _ = fs::remove_dir(&dir);
    result
}

type Engine<'a> = DeploymentEngine<'a, WindowsServiceManager, HttpHealthChecker, NoopDeploymentEvents>;

fn with_engine<T>(paths: &RipuhPaths, app: &AppName, prepare: bool, operation: impl FnOnce(&Engine<'_>) -> Result<T>) -> Result<T> {
    let registry = AppRegistry::new(paths.clone());
    administration::ordinary_path(&registry.config_path(app))?;
    let config = registry.load(app)?;
    if prepare {
        administration::prepare_release_layout(&ProcessCommandRunner, &config)?;
    } else {
        administration::verify_release_layout(&ProcessCommandRunner, &config)?;
    }
    for path in [&paths.state_dir, &paths.history_dir, &paths.locks_dir] {
        administration::ordinary_path(path)?;
    }
    let services = WindowsServiceManager::new(paths);
    let engine = DeploymentEngine::new(paths.clone(), &services, &HttpHealthChecker, &NoopDeploymentEvents);
    operation(&engine)
}

pub fn rollback(paths: &RipuhPaths, app: &AppName, release: Option<&ReleaseId>) -> Result<()> {
    with_engine(paths, app, false, |engine| engine.rollback(app, release).map(|_| ()))
}

pub fn prune(paths: &RipuhPaths, app: &AppName) -> Result<()> {
    with_engine(paths, app, false, |engine| engine.prune(app).map(|_| ()))
}
