//! Conservative protection of releases across selection and restart transactions.
//!
//! A native service may restart independently of the operator. Until a managed
//! restart/stop completes, every release selected during the interval is pinned.
//! Invocation identity is diagnostic only; pruning never depends on it.
use super::{ReleaseId, ReleaseStore, activation};
use crate::app::AppConfig;
use crate::error::{Result, RipuhError, io_error};
use crate::platform::{ServiceManager, ServiceStatus};
use crate::util::atomic_file::write_atomic;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionPins {
    releases: Vec<String>,
    observed_release: Option<String>,
    invocation: Option<String>,
}

impl SelectionPins {
    fn path(app: &AppConfig) -> PathBuf {
        app.install_root.join("selection-pins.json")
    }

    pub fn load(app: &AppConfig) -> Result<Self> {
        let path = Self::path(app);
        activation::check_ordinary(&path)?;
        match fs::read(&path) {
            Ok(bytes) => {
                let pins: Self = serde_json::from_slice(&bytes).map_err(|e| {
                    RipuhError::Validation(format!("invalid selection protection record: {e}"))
                })?;
                for id in &pins.releases {
                    ReleaseId::parse(id.as_str())?;
                }
                if pins.releases.is_empty()
                    || pins
                        .observed_release
                        .as_ref()
                        .is_some_and(|id| !pins.releases.contains(id))
                    || (pins.invocation.is_some() && pins.observed_release.is_none())
                {
                    return Err(RipuhError::Validation(
                        "inconsistent selection protection record".into(),
                    ));
                }
                Ok(pins)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(io_error(&path, e)),
        }
    }

    pub fn protects(&self, id: &ReleaseId) -> bool {
        self.releases.iter().any(|value| value == id.as_str())
    }

    /// Call under the app lock, BEFORE replacing the marker. An interruption
    /// between recording pins and publishing the marker can only retain too much.
    pub fn before_selection<S: ServiceManager>(
        app: &AppConfig,
        services: &S,
        target: &ReleaseId,
    ) -> Result<()> {
        let mut pins = Self::load(app)?;
        let current = ReleaseStore::current_release(app)?;
        if pins.releases.is_empty() {
            let recorded = services
                .invocation_id(app)
                .ok()
                .flatten()
                .and_then(|invocation| {
                    let release = super::execution::bound_release(app, &invocation)
                        .ok()
                        .flatten()?;
                    Some((release, invocation))
                });
            if let Some((id, invocation)) = recorded {
                if !pins.protects(&id) {
                    pins.releases.push(id.to_string());
                }
                pins.observed_release = Some(id.to_string());
                pins.invocation = Some(invocation);
            } else {
                let invocation = current
                    .as_ref()
                    .and_then(|id| services.observe_selected_invocation(app, id).ok().flatten());
                pins.observed_release = current.as_ref().map(ToString::to_string);
                pins.invocation = invocation;
            }
        }
        for id in current.iter().chain(std::iter::once(target)) {
            if !pins.protects(id) {
                pins.releases.push(id.to_string());
            }
        }
        let bytes = serde_json::to_vec(&pins)
            .map_err(|e| RipuhError::Message(format!("serialize selection protection: {e}")))?;
        write_atomic(&Self::path(app), &bytes, 0o644)
    }

    /// Only after a confirmed native restart or stop, with the app lock held.
    pub fn clear(app: &AppConfig) -> Result<()> {
        let path = Self::path(app);
        activation::check_ordinary(&path)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_error(&path, e)),
        }
    }

    /// Prefer the previous running release when a deferred selection has not
    /// reached the native process. If the invocation cannot be established,
    /// restore the previous selected marker; never invent a running release.
    pub fn recovery_target<S: ServiceManager>(
        app: &AppConfig,
        services: &S,
        selected: Option<&ReleaseId>,
    ) -> Result<Option<ReleaseId>> {
        let pins = Self::load(app)?;
        if !pins.releases.is_empty() {
            let running = services
                .status(app)
                .ok()
                .map(|status| pins.running(app, services, &status, selected));
            if let Some(RunningVersion::Inferred(id) | RunningVersion::Recorded(id)) = running {
                return Ok(Some(id));
            }
        }
        Ok(selected.cloned())
    }

    pub fn running<S: ServiceManager>(
        &self,
        app: &AppConfig,
        services: &S,
        status: &ServiceStatus,
        selected: Option<&ReleaseId>,
    ) -> RunningVersion {
        if status.main_pid.is_none() {
            return if (status.active_state == "inactive"
                && matches!(status.sub_state.as_str(), "dead" | "stopped"))
                || status.active_state == "failed"
            {
                RunningVersion::Stopped
            } else {
                RunningVersion::Unknown
            };
        }
        if status.active_state != "active" {
            return RunningVersion::Unknown;
        }
        if let Some(invocation) = services.invocation_id(app).ok().flatten() {
            if let Ok(Some(id)) = super::execution::bound_release(app, &invocation) {
                if services.invocation_id(app).ok().flatten().as_ref() == Some(&invocation) {
                    return RunningVersion::Recorded(id);
                }
            }
        }
        if self.releases.is_empty() {
            return selected
                .cloned()
                .map_or(RunningVersion::Unknown, RunningVersion::Inferred);
        }
        if let (Some(saved), Some(id)) = (&self.invocation, &self.observed_release) {
            if services.invocation_id(app).ok().flatten().as_ref() == Some(saved) {
                return ReleaseId::parse(id.as_str())
                    .map_or(RunningVersion::Unknown, RunningVersion::Inferred);
            }
        }
        RunningVersion::Unknown
    }
}

pub enum RunningVersion {
    Stopped,
    Unknown,
    Inferred(ReleaseId),
    Recorded(ReleaseId),
}

/// Read-only report of selected release, native identity and last execution outcome.
pub fn print_versions<S: ServiceManager>(
    app: &AppConfig,
    services: &S,
    previous: Option<&str>,
    list: bool,
) -> Result<()> {
    let selected = ReleaseStore::current_release(app)?;
    let pins = SelectionPins::load(app)?;
    let status = services.status(app)?;
    let running = pins.running(app, services, &status, selected.as_ref());
    println!(
        "Selected release: {}",
        selected.as_ref().map_or("-", ReleaseId::as_str)
    );
    println!(
        "Running release:  {}",
        match &running {
            RunningVersion::Stopped => "-",
            RunningVersion::Unknown => "unknown",
            RunningVersion::Inferred(id) | RunningVersion::Recorded(id) => id.as_str(),
        }
    );
    if matches!(&running, RunningVersion::Inferred(_)) {
        println!("Running identity: inferred from native service state");
    }
    if matches!(&running, RunningVersion::Recorded(_)) {
        println!("Running identity: recorded native invocation");
    }
    println!(
        "Pending restart:  {}",
        match &running {
            RunningVersion::Stopped => "no (service stopped)",
            RunningVersion::Unknown => "unknown",
            RunningVersion::Inferred(id) | RunningVersion::Recorded(id)
                if Some(id) == selected.as_ref() =>
                "no",
            RunningVersion::Inferred(_) | RunningVersion::Recorded(_) => "yes",
        }
    );
    if list {
        let releases = ReleaseStore::list(app)?;
        if releases.is_empty() {
            println!("\nNo releases installed.");
            return Ok(());
        }
        let width = releases
            .iter()
            .map(|release| release.id.as_str().len())
            .max()
            .unwrap_or(7)
            .max(7);
        println!(
            "\n{:<width$}  {:<30}  {:<8}  {:<16}  EXIT CODE",
            "VERSION", "STATE", "RUNNING", "LAST RUN STATUS"
        );
        for release in releases {
            let mut labels = Vec::new();
            if release.current {
                labels.push("selected");
            }
            let live = match &running {
                RunningVersion::Unknown => "Unknown",
                RunningVersion::Inferred(id) | RunningVersion::Recorded(id)
                    if id == &release.id =>
                {
                    "Yes"
                }
                _ => "No",
            };
            if previous == Some(release.id.as_str()) {
                labels.push("previous");
            }
            if pins.protects(&release.id) {
                labels.push("protected");
            }
            if labels.is_empty() {
                labels.push("installed");
            }
            use super::execution::{self, Outcome};
            let record = match execution::last(app, &release.id) {
                Ok(record) => record,
                Err(error) => {
                    eprintln!(
                        "warning: {} execution history unavailable: {error}",
                        release.id
                    );
                    None
                }
            };
            let outcome = record.as_ref().map_or(Outcome::Unknown, |r| r.outcome);
            let exit = record
                .as_ref()
                .and_then(|r| r.exit_code)
                .map_or_else(|| "-".into(), |c| c.to_string());
            println!(
                "{:<width$}  {:<30}  {:<8}  {:<16}  {}",
                release.id.as_str(),
                labels.join(", "),
                live,
                outcome.label(),
                exit
            );
        }
    }
    Ok(())
}
