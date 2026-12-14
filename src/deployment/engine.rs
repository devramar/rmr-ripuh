//! Deployment state machine.
//!
//! The engine owns orchestration, not host-specific side effects. Service lifecycle,
//! health policy, and lifecycle events are injected so release filesystem behavior is
//! testable without systemd, HTTP, or executable hooks. Activation is atomic; any
//! failure after activation enters rollback before the deployment error is returned.

use crate::app::{AppConfig, AppName, AppRegistry};
use crate::config::RipuhPaths;
use crate::deployment::artifact::{ArtifactName, ReleaseId, extract_artifact, inspect_artifact};
use crate::deployment::history::DeploymentHistory;
use crate::deployment::release::ReleaseStore;
use crate::deployment::selection::SelectionPins;
use crate::deployment::state::{AppRuntimeState, AppStateStore};
use crate::error::{Result, RipuhError, io_error};
use crate::platform::ServiceManager;
use crate::util::lock::FileLock;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeploymentPhase {
    Discovering,
    ValidatingArtifact,
    Extracting,
    ValidatingRelease,
    Installing,
    PreActivate,
    Activating,
    Restarting,
    PostActivate,
    HealthChecking,
    Succeeded,
    RollingBack,
    RolledBack,
    Failed,
    RollbackFailed,
}

impl DeploymentPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovering => "discovering",
            Self::ValidatingArtifact => "validating_artifact",
            Self::Extracting => "extracting",
            Self::ValidatingRelease => "validating_release",
            Self::Installing => "installing",
            Self::PreActivate => "pre_activate",
            Self::Activating => "activating",
            Self::Restarting => "restarting",
            Self::PostActivate => "post_activate",
            Self::HealthChecking => "health_checking",
            Self::Succeeded => "succeeded",
            Self::RollingBack => "rolling_back",
            Self::RolledBack => "rolled_back",
            Self::Failed => "failed",
            Self::RollbackFailed => "rollback_failed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DeploymentContext {
    pub deployment_id: Uuid,
    pub app: AppName,
    pub release: ReleaseId,
    pub previous_release: Option<ReleaseId>,
    pub artifact: Option<PathBuf>,
}

pub trait DeploymentEvents {
    fn gate(&self, _event: &str, _context: &DeploymentContext) -> Result<()> {
        Ok(())
    }

    fn observe(
        &self,
        _event: &str,
        _context: &DeploymentContext,
        _message: Option<&str>,
    ) -> Result<()> {
        Ok(())
    }
}

#[derive(Default)]
pub struct NoopDeploymentEvents;
impl DeploymentEvents for NoopDeploymentEvents {}

#[derive(Clone, Debug)]
pub struct HealthResult {
    pub healthy: bool,
    pub message: String,
}

/// Historical injectable transaction-test seam. Production uses AssumeHealthy;
/// this is not an application monitoring or endpoint-check feature.
pub trait HealthChecker {
    fn enabled(&self) -> bool {
        true
    }
    fn check(&self, app: &AppConfig) -> Result<HealthResult>;
}

#[derive(Default)]
pub struct AssumeHealthy;

impl HealthChecker for AssumeHealthy {
    fn enabled(&self) -> bool {
        false
    }
    fn check(&self, _app: &AppConfig) -> Result<HealthResult> {
        Ok(HealthResult {
            healthy: true,
            message: "native activation transaction completed; application correctness not checked"
                .to_owned(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct DeploymentOutcome {
    pub deployment_id: Uuid,
    pub release: ReleaseId,
    pub previous_release: Option<ReleaseId>,
    pub rolled_back: bool,
}

pub struct DeploymentEngine<'a, S, H, E> {
    paths: RipuhPaths,
    registry: AppRegistry,
    services: &'a S,
    health: &'a H,
    events: &'a E,
}

impl<'a, S, H, E> DeploymentEngine<'a, S, H, E>
where
    S: ServiceManager,
    H: HealthChecker,
    E: DeploymentEvents,
{
    pub fn new(paths: RipuhPaths, services: &'a S, health: &'a H, events: &'a E) -> Self {
        Self {
            registry: AppRegistry::new(paths.clone()),
            paths,
            services,
            health,
            events,
        }
    }

    pub fn deploy(
        &self,
        app_name: &AppName,
        artifact_name: &ArtifactName,
        archive: &Path,
        checksum: &str,
    ) -> Result<DeploymentOutcome> {
        if &artifact_name.app != app_name {
            return Err(RipuhError::Validation(format!(
                "artifact belongs to '{}' not '{}'",
                artifact_name.app, app_name
            )));
        }

        let _lock = FileLock::acquire(self.app_lock_path(app_name))?;
        let app = self.registry.load(app_name)?;
        let selected = ReleaseStore::current_release(&app)?;
        let previous_release =
            SelectionPins::recovery_target(&app, self.services, selected.as_ref())?;
        let context = DeploymentContext {
            deployment_id: Uuid::new_v4(),
            app: app_name.clone(),
            release: artifact_name.release.clone(),
            previous_release: previous_release.clone(),
            artifact: Some(archive.to_path_buf()),
        };
        let history = self.history();

        self.phase(&history, DeploymentPhase::Discovering, &context, None);
        let _ = self.events.observe("deploy.started", &context, None);

        let result = self.deploy_inner(&app, artifact_name, archive, checksum, &context, &history);

        if let Err(error) = &result {
            self.record_deployment_failure(app_name, &context, &history, error);
        }
        result
    }

    fn deploy_inner(
        &self,
        app: &AppConfig,
        artifact_name: &ArtifactName,
        archive: &Path,
        checksum: &str,
        context: &DeploymentContext,
        history: &DeploymentHistory,
    ) -> Result<DeploymentOutcome> {
        self.phase(history, DeploymentPhase::ValidatingArtifact, context, None);
        inspect_artifact(archive, artifact_name, checksum)?;
        let _ = self.events.observe("artifact.validated", context, None);

        let installed = self.prepare_release(app, artifact_name, archive, context, history)?;

        if let Err(error) = self.events.gate("deploy.pre_activate", context) {
            // No activation happened yet, so the new immutable release can be removed
            // without affecting the currently running version.
            let _ = fs::remove_dir_all(&installed);
            return Err(error);
        }
        self.phase(history, DeploymentPhase::PreActivate, context, None);

        self.phase(history, DeploymentPhase::Activating, context, None);
        SelectionPins::before_selection(app, self.services, &artifact_name.release)?;
        ReleaseStore::activate(app, &artifact_name.release)?;

        self.phase(history, DeploymentPhase::Restarting, context, None);
        if let Err(error) = self.services.restart(app) {
            return self.rollback_after_failure(
                app,
                context,
                history,
                RipuhError::Message(format!("service restart failed: {error}")),
            );
        }

        if let Err(error) = self.events.gate("deploy.post_activate", context) {
            return self.rollback_after_failure(app, context, history, error);
        }
        self.phase(history, DeploymentPhase::PostActivate, context, None);

        let health = self.check_new_release_health(app, context, history)?;
        if let Err(error) =
            self.record_success(app, artifact_name, context, history, health.message)
        {
            return self.rollback_after_failure(app, context, history, error);
        }

        Ok(DeploymentOutcome {
            deployment_id: context.deployment_id,
            release: context.release.clone(),
            previous_release: context.previous_release.clone(),
            rolled_back: false,
        })
    }

    fn prepare_release(
        &self,
        app: &AppConfig,
        artifact_name: &ArtifactName,
        archive: &Path,
        context: &DeploymentContext,
        history: &DeploymentHistory,
    ) -> Result<PathBuf> {
        // Publish by rename within the destination filesystem. On Linux, even
        // directories on the same disk may be separate mounts in the updater's
        // systemd sandbox. On Windows, staging here also preserves inherited ACLs.
        let releases = ReleaseStore::releases_dir(app);
        super::activation::check_ordinary(&releases)?;
        fs::create_dir_all(&releases).map_err(|error| io_error(&releases, error))?;
        let staging_parent = releases.join(format!(".stage-{}", context.deployment_id));
        let staging = staging_parent.join("release");
        super::activation::check_ordinary(&staging_parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&staging_parent)
                .map_err(|error| io_error(&staging_parent, error))?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&staging_parent).map_err(|error| io_error(&staging_parent, error))?;

        let prepared = (|| -> Result<PathBuf> {
            self.phase(history, DeploymentPhase::Extracting, context, None);
            extract_artifact(archive, &staging)?;

            self.phase(history, DeploymentPhase::ValidatingRelease, context, None);
            let executable = staging.join(&app.entrypoint);
            let metadata =
                fs::metadata(&executable).map_err(|error| io_error(&executable, error))?;
            if !metadata.is_file() {
                return Err(RipuhError::Validation(format!(
                    "configured entrypoint missing from release: {}",
                    app.entrypoint.display()
                )));
            }
            ensure_executable(&executable)?;

            self.phase(history, DeploymentPhase::Installing, context, None);
            let installed = ReleaseStore::install_staged(app, &artifact_name.release, &staging)?;
            if self.paths.platform == crate::platform::HostPlatform::Linux {
                if let Err(error) = super::execution::installed(app, &artifact_name.release) {
                    eprintln!("warning: unable to initialize execution summary: {error}");
                }
            }
            Ok(installed)
        })();

        match prepared {
            Ok(installed) => {
                let _ = fs::remove_dir(&staging_parent);
                Ok(installed)
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&staging_parent);
                Err(error)
            }
        }
    }

    fn check_new_release_health(
        &self,
        app: &AppConfig,
        context: &DeploymentContext,
        history: &DeploymentHistory,
    ) -> Result<HealthResult> {
        if !self.health.enabled() {
            return self.health.check(app);
        }
        self.phase(history, DeploymentPhase::HealthChecking, context, None);
        let health = match self.health.check(app) {
            Ok(result) => result,
            Err(error) => {
                let message = format!("health check errored: {error}");
                let _ = self
                    .events
                    .observe("health.failed", context, Some(&message));
                return self.rollback_after_failure(
                    app,
                    context,
                    history,
                    RipuhError::Message(message),
                );
            }
        };

        if !health.healthy {
            let _ = self
                .events
                .observe("health.failed", context, Some(&health.message));
            return self.rollback_after_failure(
                app,
                context,
                history,
                RipuhError::Message(format!("health check failed: {}", health.message)),
            );
        }

        let _ = self
            .events
            .observe("health.passed", context, Some(&health.message));
        Ok(health)
    }

    fn record_success(
        &self,
        app: &AppConfig,
        artifact_name: &ArtifactName,
        context: &DeploymentContext,
        history: &DeploymentHistory,
        health_message: String,
    ) -> Result<()> {
        let state = AppRuntimeState {
            last_deployment_id: Some(context.deployment_id.to_string()),
            current_release: Some(artifact_name.release.to_string()),
            previous_release: context.previous_release.as_ref().map(ToString::to_string),
            last_deployment_status: Some("success".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false,
            message: Some(health_message),
        };
        AppStateStore::new(self.paths.clone()).save(&app.name, &state)?;

        self.phase(history, DeploymentPhase::Succeeded, context, None);
        let _ = self.events.observe("deploy.succeeded", context, None);
        // Do not prune if pin cleanup fails: an old process may still need its files.
        if SelectionPins::clear(app).is_ok() {
            let _ = ReleaseStore::prune(app, context.previous_release.as_ref());
        }
        Ok(())
    }

    fn record_deployment_failure(
        &self,
        app_name: &AppName,
        context: &DeploymentContext,
        history: &DeploymentHistory,
        error: &RipuhError,
    ) {
        self.phase(
            history,
            DeploymentPhase::Failed,
            context,
            Some(&error.to_string()),
        );
        let _ = self
            .events
            .observe("deploy.failed", context, Some(&error.to_string()));

        let store = AppStateStore::new(self.paths.clone());
        let mut state = store.load(app_name).unwrap_or_default();
        let deployment_id = context.deployment_id.to_string();

        // Rollback writes a more useful terminal state. Do not erase it when the
        // overall deployment returns its expected error to the caller.
        let rollback_already_recorded = state.last_deployment_id.as_deref()
            == Some(deployment_id.as_str())
            && matches!(
                state.last_deployment_status.as_deref(),
                Some("rolled_back" | "rollback_failed")
            );
        if rollback_already_recorded {
            return;
        }

        state.last_deployment_id = Some(deployment_id);
        state.last_deployment_status = Some("failed".to_owned());
        state.last_deployment_unix_time = Some(AppStateStore::now());
        state.message = Some(error.to_string());
        let _ = store.save(app_name, &state);
    }

    fn rollback_after_failure<T>(
        &self,
        app: &AppConfig,
        context: &DeploymentContext,
        history: &DeploymentHistory,
        original: RipuhError,
    ) -> Result<T> {
        self.phase(
            history,
            DeploymentPhase::RollingBack,
            context,
            Some(&original.to_string()),
        );
        let _ = self
            .events
            .observe("rollback.started", context, Some(&original.to_string()));

        let Some(previous) = &context.previous_release else {
            let stop_error = self.services.stop(app).err().map(|error| error.to_string());
            let clear_error = ReleaseStore::clear_current(app)
                .err()
                .map(|error| error.to_string());
            let cleanup = [stop_error, clear_error]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("; ");
            let reason = if cleanup.is_empty() {
                "no previous release exists; failed release was stopped and deactivated".to_owned()
            } else {
                format!("no previous release exists and cleanup failed: {cleanup}")
            };
            return self.rollback_failed(app, context, history, &original, reason);
        };

        if let Err(error) = ReleaseStore::activate(app, previous) {
            return self.rollback_failed(
                app,
                context,
                history,
                &original,
                format!("failed to reactivate previous release '{previous}': {error}"),
            );
        }
        if let Err(error) = self.services.restart(app) {
            return self.rollback_failed(
                app,
                context,
                history,
                &original,
                format!("failed to restart previous release '{previous}': {error}"),
            );
        }

        let previous_health = match self.health.check(app) {
            Ok(result) => result,
            Err(error) => HealthResult {
                healthy: false,
                message: format!("health check errored: {error}"),
            },
        };
        if !previous_health.healthy {
            return self.rollback_failed(
                app,
                context,
                history,
                &original,
                format!(
                    "rollback health verification failed: {}",
                    previous_health.message
                ),
            );
        }

        let state = AppRuntimeState {
            last_deployment_id: Some(context.deployment_id.to_string()),
            current_release: Some(previous.to_string()),
            previous_release: Some(context.release.to_string()),
            last_deployment_status: Some("rolled_back".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false,
            message: Some(original.to_string()),
        };
        if AppStateStore::new(self.paths.clone())
            .save(&app.name, &state)
            .is_ok()
        {
            let _ = SelectionPins::clear(app);
        }

        self.phase(
            history,
            DeploymentPhase::RolledBack,
            context,
            Some(&original.to_string()),
        );
        let _ = self
            .events
            .observe("rollback.succeeded", context, Some(&original.to_string()));

        Err(RipuhError::Message(format!(
            "deployment failed and was rolled back to {previous}: {original}"
        )))
    }

    fn rollback_failed<T>(
        &self,
        app: &AppConfig,
        context: &DeploymentContext,
        history: &DeploymentHistory,
        original: &RipuhError,
        reason: String,
    ) -> Result<T> {
        let current_release = ReleaseStore::current_release(app)
            .ok()
            .flatten()
            .map(|release| release.to_string());
        let message = format!("new release failed: {original}; {reason}");
        let state = AppRuntimeState {
            last_deployment_id: Some(context.deployment_id.to_string()),
            current_release,
            previous_release: Some(context.release.to_string()),
            last_deployment_status: Some("rollback_failed".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: true,
            message: Some(message),
        };
        let _ = AppStateStore::new(self.paths.clone()).save(&app.name, &state);

        self.phase(
            history,
            DeploymentPhase::RollbackFailed,
            context,
            Some(&reason),
        );
        let _ = self
            .events
            .observe("rollback.failed", context, Some(&reason));

        Err(RipuhError::Message(format!(
            "deployment failed ({original}) and rollback failed: {reason}"
        )))
    }

    pub fn rollback(&self, app_name: &AppName, target: Option<&ReleaseId>) -> Result<ReleaseId> {
        let _lock = FileLock::acquire(self.app_lock_path(app_name))?;
        let app = self.registry.load(app_name)?;
        let current = ReleaseStore::current_release(&app)?;
        let target = self.resolve_rollback_target(&app, app_name, current.as_ref(), target)?;
        if current.as_ref() == Some(&target) {
            return Err(RipuhError::Validation(format!(
                "release '{target}' is already current"
            )));
        }
        self.activate_existing(&app, current, target, true)
    }

    /// Select an installed release without touching the running process, or reuse
    /// the native activation/recovery transaction for an immediate restart.
    pub fn set_version(
        &self,
        app_name: &AppName,
        target: &ReleaseId,
        restart_now: bool,
    ) -> Result<()> {
        let _lock = FileLock::acquire(self.app_lock_path(app_name))?;
        let app = self.registry.load(app_name)?;
        let current = ReleaseStore::current_release(&app)?;
        if restart_now {
            return self
                .activate_existing(&app, current, target.clone(), false)
                .map(|_| ());
        }
        self.validate_installed(&app, target)?;
        if current.as_ref() == Some(target) {
            return Ok(());
        }
        let store = AppStateStore::new(self.paths.clone());
        let mut state = store.load(app_name)?;
        SelectionPins::before_selection(&app, self.services, target)?;
        ReleaseStore::activate(&app, target)?;
        state.current_release = Some(target.to_string());
        state.previous_release = current.as_ref().map(ToString::to_string);
        if let Err(error) = store.save(app_name, &state) {
            let restore = match &current {
                Some(id) => ReleaseStore::activate(&app, id),
                None => ReleaseStore::clear_current(&app),
            };
            return match restore {
                Ok(()) => Err(error),
                Err(restore) => Err(RipuhError::Message(format!(
                    "selection state update failed: {error}; marker restoration failed: {restore}"
                ))),
            };
        }
        let _ = self
            .history()
            .append(Uuid::new_v4(), app_name, target, "version_selected", None);
        Ok(())
    }

    fn validate_installed(&self, app: &AppConfig, target: &ReleaseId) -> Result<()> {
        let directory = super::activation::installed(&app.install_root, target)?;
        let executable = directory.join(&app.entrypoint);
        super::activation::check_ordinary(&executable)?;
        if !executable.is_file() {
            return Err(RipuhError::Validation(format!(
                "release '{target}' has no configured entrypoint"
            )));
        }
        ensure_executable(&executable)
    }

    fn activate_existing(
        &self,
        app: &AppConfig,
        current: Option<ReleaseId>,
        target: ReleaseId,
        legacy: bool,
    ) -> Result<ReleaseId> {
        self.validate_installed(app, &target)?;
        let app_name = &app.name;
        let current = SelectionPins::recovery_target(app, self.services, current.as_ref())?;
        let store = AppStateStore::new(self.paths.clone());
        let previous = store.load(app_name)?.previous_release;
        let context = DeploymentContext {
            deployment_id: Uuid::new_v4(),
            app: app_name.clone(),
            release: target.clone(),
            previous_release: current.clone(),
            artifact: None,
        };
        let history = self.history();
        let requested = if legacy {
            "manual rollback requested"
        } else {
            "manual version activation requested"
        };
        self.phase(
            &history,
            DeploymentPhase::RollingBack,
            &context,
            Some(requested),
        );
        let _ = self
            .events
            .observe("rollback.started", &context, Some(requested));

        SelectionPins::before_selection(app, self.services, &target)?;
        ReleaseStore::activate(app, &target)?;
        if let Err(error) = self.services.restart(app) {
            return self.restore_after_manual_rollback_failure(
                app,
                current.as_ref(),
                &target,
                &context,
                &history,
                format!("service restart failed: {error}"),
            );
        }

        let health = match self.health.check(app) {
            Ok(result) => result,
            Err(error) => HealthResult {
                healthy: false,
                message: format!("health check errored: {error}"),
            },
        };
        if !health.healthy {
            let _ = self
                .events
                .observe("health.failed", &context, Some(&health.message));
            return self.restore_after_manual_rollback_failure(
                app,
                current.as_ref(),
                &target,
                &context,
                &history,
                format!("health check failed: {}", health.message),
            );
        }
        if self.health.enabled() {
            let _ = self
                .events
                .observe("health.passed", &context, Some(&health.message));
        }

        let state = AppRuntimeState {
            last_deployment_id: None,
            current_release: Some(target.to_string()),
            previous_release: if current.as_ref() == Some(&target) {
                previous
            } else {
                current.as_ref().map(ToString::to_string)
            },
            last_deployment_status: Some(
                if legacy {
                    "manual_rollback"
                } else {
                    "manual_activation"
                }
                .to_owned(),
            ),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false,
            message: Some(health.message),
        };
        if let Err(error) = store.save(app_name, &state) {
            return self.restore_after_manual_rollback_failure(
                app,
                current.as_ref(),
                &target,
                &context,
                &history,
                format!("failed recording rollback state: {error}"),
            );
        }

        let succeeded = if legacy {
            "manual rollback succeeded"
        } else {
            "manual version activation succeeded"
        };
        self.phase(
            &history,
            DeploymentPhase::RolledBack,
            &context,
            Some(succeeded),
        );
        let _ = self
            .events
            .observe("rollback.succeeded", &context, Some(succeeded));
        let _ = SelectionPins::clear(app);
        Ok(target)
    }

    fn resolve_rollback_target(
        &self,
        app: &AppConfig,
        app_name: &AppName,
        current: Option<&ReleaseId>,
        requested: Option<&ReleaseId>,
    ) -> Result<ReleaseId> {
        if let Some(requested) = requested {
            return Ok(requested.clone());
        }

        let state = AppStateStore::new(self.paths.clone()).load(app_name)?;
        if let Some(previous) = state.previous_release.as_deref() {
            return ReleaseId::parse(previous);
        }

        ReleaseStore::list(app)?
            .into_iter()
            .find(|release| Some(&release.id) != current)
            .map(|release| release.id)
            .ok_or_else(|| {
                RipuhError::Validation(format!("no rollback release available for {app_name}"))
            })
    }

    fn restore_after_manual_rollback_failure(
        &self,
        app: &AppConfig,
        previous_current: Option<&ReleaseId>,
        attempted_target: &ReleaseId,
        context: &DeploymentContext,
        history: &DeploymentHistory,
        original_reason: String,
    ) -> Result<ReleaseId> {
        let store = AppStateStore::new(self.paths.clone());
        let Some(previous_current) = previous_current else {
            return self.fail_manual_rollback_without_previous(
                app,
                attempted_target,
                context,
                history,
                &store,
                original_reason,
            );
        };

        let restore_result = ReleaseStore::activate(app, previous_current)
            .and_then(|_| self.services.restart(app))
            .and_then(|_| {
                let health = self.health.check(app)?;
                if health.healthy {
                    Ok(health.message)
                } else {
                    Err(RipuhError::Message(format!(
                        "restored release health check failed: {}",
                        health.message
                    )))
                }
            });

        match restore_result {
            Ok(restored_health) => {
                let message = format!(
                    "manual rollback target '{attempted_target}' failed ({original_reason}); \
                     restored '{previous_current}' successfully: {restored_health}"
                );
                let state = AppRuntimeState {
                    last_deployment_id: None,
                    current_release: Some(previous_current.to_string()),
                    previous_release: Some(attempted_target.to_string()),
                    last_deployment_status: Some("manual_rollback_reverted".to_owned()),
                    last_deployment_unix_time: Some(AppStateStore::now()),
                    degraded: false,
                    message: Some(message.clone()),
                };
                if store.save(&app.name, &state).is_ok() {
                    let _ = SelectionPins::clear(app);
                }
                self.phase(
                    history,
                    DeploymentPhase::RollbackFailed,
                    context,
                    Some(&message),
                );
                let _ = self
                    .events
                    .observe("rollback.failed", context, Some(&message));
                Err(RipuhError::Message(message))
            }
            Err(recovery_error) => {
                let message = format!(
                    "manual rollback target '{attempted_target}' failed ({original_reason}); \
                     restoring '{previous_current}' also failed: {recovery_error}"
                );
                let state = AppRuntimeState {
                    last_deployment_id: None,
                    current_release: ReleaseStore::current_release(app)
                        .ok()
                        .flatten()
                        .map(|release| release.to_string()),
                    previous_release: Some(attempted_target.to_string()),
                    last_deployment_status: Some("manual_rollback_failed".to_owned()),
                    last_deployment_unix_time: Some(AppStateStore::now()),
                    degraded: true,
                    message: Some(message.clone()),
                };
                let _ = store.save(&app.name, &state);
                self.phase(
                    history,
                    DeploymentPhase::RollbackFailed,
                    context,
                    Some(&message),
                );
                let _ = self
                    .events
                    .observe("rollback.failed", context, Some(&message));
                Err(RipuhError::Message(message))
            }
        }
    }

    fn fail_manual_rollback_without_previous(
        &self,
        app: &AppConfig,
        attempted_target: &ReleaseId,
        context: &DeploymentContext,
        history: &DeploymentHistory,
        store: &AppStateStore,
        original_reason: String,
    ) -> Result<ReleaseId> {
        let stop_error = self.services.stop(app).err().map(|error| error.to_string());
        let clear_error = ReleaseStore::clear_current(app)
            .err()
            .map(|error| error.to_string());
        let recovery = [stop_error, clear_error]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("; ");

        let message = if recovery.is_empty() {
            format!(
                "manual rollback target '{attempted_target}' failed ({original_reason}); \
                 no previous current release exists"
            )
        } else {
            format!(
                "manual rollback target '{attempted_target}' failed ({original_reason}); \
                 no previous current release exists and cleanup failed: {recovery}"
            )
        };

        let state = AppRuntimeState {
            last_deployment_id: None,
            current_release: ReleaseStore::current_release(app)
                .ok()
                .flatten()
                .map(|release| release.to_string()),
            previous_release: Some(attempted_target.to_string()),
            last_deployment_status: Some("manual_rollback_failed".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: true,
            message: Some(message.clone()),
        };
        let _ = store.save(&app.name, &state);
        self.phase(
            history,
            DeploymentPhase::RollbackFailed,
            context,
            Some(&message),
        );
        let _ = self
            .events
            .observe("rollback.failed", context, Some(&message));
        Err(RipuhError::Message(message))
    }

    pub fn prune(&self, app_name: &AppName) -> Result<Vec<ReleaseId>> {
        let _lock = FileLock::acquire(self.app_lock_path(app_name))?;
        let app = self.registry.load(app_name)?;
        let state = AppStateStore::new(self.paths.clone()).load(app_name)?;
        let previous = state.previous_release.map(ReleaseId::parse).transpose()?;
        ReleaseStore::prune(&app, previous.as_ref())
    }

    fn app_lock_path(&self, app_name: &AppName) -> PathBuf {
        self.paths.locks_dir.join(format!("app-{app_name}.lock"))
    }

    fn history(&self) -> DeploymentHistory {
        DeploymentHistory::new(self.paths.history_dir.join("deployments.jsonl"))
    }

    fn phase(
        &self,
        history: &DeploymentHistory,
        phase: DeploymentPhase,
        context: &DeploymentContext,
        message: Option<&str>,
    ) {
        let _ = history.append(
            context.deployment_id,
            &context.app,
            &context.release,
            phase.as_str(),
            message.map(ToOwned::to_owned),
        );
    }
}

#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mode = fs::metadata(path)
        .map_err(|error| io_error(path, error))?
        .permissions()
        .mode();
    if mode & 0o111 == 0 {
        return Err(RipuhError::Validation(format!(
            "configured entrypoint is not executable: {}",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_executable(path: &Path) -> Result<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(RipuhError::Validation(format!(
            "configured entrypoint is not a file: {}",
            path.display()
        )))
    }
}
