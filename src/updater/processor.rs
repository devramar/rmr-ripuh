//! Ready-marker discovery and privileged automatic artifact processing.
//!
//! The `deploy` account can write ingress files but cannot activate releases. This
//! module is the boundary that turns a completed `.ready` marker into a privileged
//! deployment. Every entry in the ready directory is drained so a malformed file,
//! symlink, or directory cannot keep `systemd.path` permanently triggered.

use crate::app::AppName;
use crate::config::RipuhPaths;
use crate::deployment::{parse_checksum, ArtifactName};
use crate::error::{io_error, Result, RipuhError};
use crate::hooks::{HookContext, HookDispatcher};
use crate::privilege::PrivilegedOperations;
use crate::util::command::CommandRunner;
use crate::util::lock::FileLock;
use crate::util::secure_file::{open_regular_nofollow, read_text_nofollow_limited};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Clone, Debug, Default)]
pub struct UpdaterStatus {
    pub ready: usize,
    pub payloads: usize,
    pub quarantined: usize,
}

pub fn status(paths: &RipuhPaths) -> Result<UpdaterStatus> {
    Ok(UpdaterStatus {
        ready: count_entries(&paths.incoming_ready_dir)?,
        payloads: count_entries(&paths.incoming_payloads_dir)?,
        quarantined: count_dirs(&paths.quarantine_dir)?,
    })
}

fn count_entries(path: &Path) -> Result<usize> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(io_error(path, error)),
    };

    let mut count = 0;
    for entry in entries {
        entry.map_err(RipuhError::PlainIo)?;
        count += 1;
    }
    Ok(count)
}

fn count_dirs(path: &Path) -> Result<usize> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(io_error(path, error)),
    };

    let mut count = 0;
    for entry in entries {
        if entry
            .map_err(RipuhError::PlainIo)?
            .file_type()
            .map_err(RipuhError::PlainIo)?
            .is_dir()
        {
            count += 1;
        }
    }
    Ok(count)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Rejection {
    reason: String,
    application: Option<String>,
    detected_unix_time: u64,
    ready_file: String,
}

impl<'a, R: CommandRunner> PrivilegedOperations<'a, R> {
    pub fn process_updater(&self) -> Result<usize> {
        if self.hook_depth() > 0 {
            return Err(RipuhError::Validation(
                "the automatic updater cannot be invoked recursively from a lifecycle hook"
                    .to_owned(),
            ));
        }

        let paths = self.paths();
        let _lock = FileLock::acquire(paths.locks_dir.join("updater.lock"))?;
        ensure_ingress_dirs(paths)?;

        let mut markers = fs::read_dir(&paths.incoming_ready_dir)
            .map_err(|error| io_error(&paths.incoming_ready_dir, error))?
            .map(|entry| entry.map(|entry| entry.path()).map_err(RipuhError::PlainIo))
            .collect::<Result<Vec<_>>>()?;
        markers.sort();

        let mut processed = 0;
        for marker in markers {
            match self.process_ready_marker(&marker) {
                Ok(()) => processed += 1,
                Err(error) => {
                    tracing::error!(
                        marker = %marker.display(),
                        error = %error,
                        "automatic artifact processing failed"
                    );
                    self.observe_updater_error(paths, &error);

                    // A valid marker is quarantined by `process_ready_marker`. If parsing
                    // failed before that point, quarantine the marker alone so the ready
                    // directory is still drained and systemd.path can settle.
                    if path_entry_exists(&marker) {
                        let _ = quarantine_files(
                            paths,
                            &marker,
                            None,
                            None,
                            &error.to_string(),
                            None,
                        );
                    }
                }
            }
        }

        Ok(processed)
    }

    fn observe_updater_error(&self, paths: &RipuhPaths, error: &RipuhError) {
        let hooks = HookDispatcher::new(self.runner(), paths.clone(), self.hook_depth());
        let _ = hooks.dispatch(
            "updater.error",
            &HookContext {
                message: Some(error.to_string()),
                ..Default::default()
            },
            false,
        );
    }

    fn process_ready_marker(&self, marker: &Path) -> Result<()> {
        validate_ready_marker(marker)?;

        let paths = self.paths();
        let artifact = artifact_from_marker(marker)?;
        let archive = paths
            .incoming_payloads_dir
            .join(artifact.archive_filename());
        let checksum_path = paths
            .incoming_payloads_dir
            .join(artifact.checksum_filename());

        let hooks = HookDispatcher::new(self.runner(), paths.clone(), self.hook_depth());
        let context = HookContext {
            app: Some(artifact.app.clone()),
            release: Some(artifact.release.to_string()),
            artifact: Some(archive.display().to_string()),
            ..Default::default()
        };
        let _ = hooks.dispatch("artifact.received", &context, false);

        let result = (|| -> Result<()> {
            // Payloads are deploy-account-owned. Open the final path component with
            // O_NOFOLLOW and validate the opened descriptor instead of trusting a
            // raceable metadata check.
            let checksum_text = read_text_nofollow_limited(&checksum_path, 8 * 1024)?;
            let checksum = parse_checksum(&checksum_text)?;
            let mut source = open_regular_nofollow(&archive)?;

            // Deployment first copies this already-open descriptor into root-owned,
            // bounded staging. Inspection and extraction therefore consume stable bytes.
            self.deploy_from_reader(&artifact.app, &artifact, &checksum, &mut source)
        })();

        match result {
            Ok(()) => {
                remove_if_exists(marker)?;
                remove_if_exists(&archive)?;
                remove_if_exists(&checksum_path)?;
                Ok(())
            }
            Err(error) => {
                let _ = hooks.dispatch(
                    "artifact.rejected",
                    &HookContext {
                        message: Some(error.to_string()),
                        ..context.clone()
                    },
                    false,
                );
                quarantine_files(
                    paths,
                    marker,
                    Some(&archive),
                    Some(&checksum_path),
                    &error.to_string(),
                    Some(&artifact.app),
                )?;
                Err(error)
            }
        }
    }
}

fn ensure_ingress_dirs(paths: &RipuhPaths) -> Result<()> {
    for path in [
        &paths.incoming_ready_dir,
        &paths.incoming_payloads_dir,
        &paths.quarantine_dir,
    ] {
        fs::create_dir_all(path).map_err(|error| io_error(path, error))?;
    }
    Ok(())
}

fn validate_ready_marker(marker: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(marker).map_err(|error| io_error(marker, error))?;
    if !metadata.file_type().is_file() {
        return Err(RipuhError::Validation(format!(
            "ready marker is not a regular file: {}",
            marker.display()
        )));
    }
    if metadata.len() > 1024 {
        return Err(RipuhError::Validation(format!(
            "ready marker exceeds 1024 byte limit: {}",
            marker.display()
        )));
    }
    Ok(())
}

fn artifact_from_marker(marker: &Path) -> Result<ArtifactName> {
    let filename = marker
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            RipuhError::Validation("ready-marker filename must be UTF-8".to_owned())
        })?;
    let base = filename.strip_suffix(".ready").ok_or_else(|| {
        RipuhError::Validation(format!("ready marker must end in .ready: {filename}"))
    })?;
    ArtifactName::parse_base(base)
}

fn quarantine_files(
    paths: &RipuhPaths,
    marker: &Path,
    archive: Option<&Path>,
    checksum: Option<&Path>,
    reason: &str,
    app: Option<&AppName>,
) -> Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let directory = paths
        .quarantine_dir
        .join(format!("{now}-{}", Uuid::new_v4()));
    fs::create_dir_all(&directory).map_err(|error| io_error(&directory, error))?;

    for source in [Some(marker), archive, checksum].into_iter().flatten() {
        if !path_entry_exists(source) {
            continue;
        }
        let filename = source.file_name().ok_or_else(|| {
            RipuhError::Validation("quarantine source has no filename".to_owned())
        })?;
        let target = directory.join(filename);
        fs::rename(source, &target).map_err(|error| io_error(source, error))?;
    }

    let rejection = Rejection {
        reason: reason.to_owned(),
        application: app.map(ToString::to_string),
        detected_unix_time: now,
        ready_file: marker
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("unknown")
            .to_owned(),
    };
    let bytes = serde_json::to_vec_pretty(&rejection)
        .map_err(|error| RipuhError::Message(format!("failed to serialize rejection: {error}")))?;
    crate::util::atomic_file::write_atomic(&directory.join("rejection.json"), &bytes, 0o644)?;

    Ok(directory)
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(path, error)),
    }
}

fn path_entry_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}
