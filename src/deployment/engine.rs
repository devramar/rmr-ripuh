//! Deployment state machine. Filesystem activation is atomic; health and event policy are injected.

use crate::app::{AppConfig, AppName, AppRegistry};
use crate::config::RipuhPaths;
use crate::deployment::artifact::{extract_artifact, inspect_artifact, ArtifactName, ReleaseId};
use crate::deployment::history::DeploymentHistory;
use crate::deployment::release::ReleaseStore;
use crate::deployment::state::{AppRuntimeState, AppStateStore};
use crate::error::{io_error, Result, RipuhError};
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
            Self::Discovering => "discovering", Self::ValidatingArtifact => "validating_artifact", Self::Extracting => "extracting",
            Self::ValidatingRelease => "validating_release", Self::Installing => "installing", Self::PreActivate => "pre_activate",
            Self::Activating => "activating", Self::Restarting => "restarting", Self::PostActivate => "post_activate",
            Self::HealthChecking => "health_checking", Self::Succeeded => "succeeded", Self::RollingBack => "rolling_back",
            Self::RolledBack => "rolled_back", Self::Failed => "failed", Self::RollbackFailed => "rollback_failed",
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
    fn gate(&self, _event: &str, _ctx: &DeploymentContext) -> Result<()> { Ok(()) }
    fn observe(&self, _event: &str, _ctx: &DeploymentContext, _message: Option<&str>) -> Result<()> { Ok(()) }
}

#[derive(Default)]
pub struct NoopDeploymentEvents;
impl DeploymentEvents for NoopDeploymentEvents {}

#[derive(Clone, Debug)]
pub struct HealthResult { pub healthy: bool, pub message: String }

pub trait HealthChecker {
    fn check(&self, app: &AppConfig) -> Result<HealthResult>;
}

#[derive(Default)]
pub struct AssumeHealthy;
impl HealthChecker for AssumeHealthy {
    fn check(&self, _app: &AppConfig) -> Result<HealthResult> { Ok(HealthResult { healthy: true, message: "health checking not configured".to_owned() }) }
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
where S: ServiceManager, H: HealthChecker, E: DeploymentEvents {
    pub fn new(paths: RipuhPaths, services: &'a S, health: &'a H, events: &'a E) -> Self {
        Self { registry: AppRegistry::new(paths.clone()), paths, services, health, events }
    }

    pub fn deploy(&self, app_name: &AppName, artifact_name: &ArtifactName, archive: &Path, checksum: &str) -> Result<DeploymentOutcome> {
        if &artifact_name.app != app_name { return Err(RipuhError::Validation(format!("artifact belongs to '{}' not '{}'", artifact_name.app, app_name))); }
        let _lock = FileLock::acquire(self.paths.locks_dir.join(format!("app-{app_name}.lock")))?;
        let app = self.registry.load(app_name)?;
        let id = Uuid::new_v4();
        let previous = ReleaseStore::current_release(&app)?;
        let ctx = DeploymentContext { deployment_id: id, app: app_name.clone(), release: artifact_name.release.clone(), previous_release: previous.clone(), artifact: Some(archive.to_path_buf()) };
        let history = DeploymentHistory::new(self.paths.history_dir.join("deployments.jsonl"));
        self.phase(&history, DeploymentPhase::Discovering, &ctx, None);
        let _ = self.events.observe("deploy.started", &ctx, None);

        let result = self.deploy_inner(&app, artifact_name, archive, checksum, &ctx, &history);
        if let Err(error) = &result {
            self.phase(&history, DeploymentPhase::Failed, &ctx, Some(&error.to_string()));
            let _ = self.events.observe("deploy.failed", &ctx, Some(&error.to_string()));
            let store = AppStateStore::new(self.paths.clone());
            let mut state = store.load(app_name).unwrap_or_default();
            let deployment_id = ctx.deployment_id.to_string();
            let rollback_already_recorded = state.last_deployment_id.as_deref() == Some(deployment_id.as_str())
                && matches!(state.last_deployment_status.as_deref(), Some("rolled_back" | "rollback_failed"));
            if !rollback_already_recorded {
                state.last_deployment_id = Some(deployment_id);
                state.last_deployment_status = Some("failed".to_owned());
                state.last_deployment_unix_time = Some(AppStateStore::now());
                state.message = Some(error.to_string());
                let _ = store.save(app_name, &state);
            }
        }
        result
    }

    fn deploy_inner(&self, app: &AppConfig, artifact_name: &ArtifactName, archive: &Path, checksum: &str, ctx: &DeploymentContext, history: &DeploymentHistory) -> Result<DeploymentOutcome> {
        self.phase(history, DeploymentPhase::ValidatingArtifact, ctx, None);
        let _inspected = inspect_artifact(archive, artifact_name, checksum)?;
        let _ = self.events.observe("artifact.validated", ctx, None);

        let staging_parent = self.paths.staging_dir.join(ctx.deployment_id.to_string());
        let staging = staging_parent.join("release");
        fs::create_dir_all(&staging_parent).map_err(|e| io_error(&staging_parent, e))?;

        let prepared = (|| -> Result<PathBuf> {
            self.phase(history, DeploymentPhase::Extracting, ctx, None);
            extract_artifact(archive, &staging)?;

            self.phase(history, DeploymentPhase::ValidatingRelease, ctx, None);
            let executable = staging.join(&app.entrypoint);
            let meta = fs::metadata(&executable).map_err(|e| io_error(&executable, e))?;
            if !meta.is_file() {
                return Err(RipuhError::Validation(format!(
                    "configured entrypoint missing from release: {}",
                    app.entrypoint.display()
                )));
            }
            ensure_executable(&executable)?;

            self.phase(history, DeploymentPhase::Installing, ctx, None);
            ReleaseStore::install_staged(app, &artifact_name.release, &staging)
        })();

        let installed = match prepared {
            Ok(path) => {
                let _ = fs::remove_dir(&staging_parent);
                path
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&staging_parent);
                return Err(error);
            }
        };

        if let Err(error) = self.events.gate("deploy.pre_activate", ctx) {
            let _ = fs::remove_dir_all(&installed);
            return Err(error);
        }
        self.phase(history, DeploymentPhase::PreActivate, ctx, None);
        self.phase(history, DeploymentPhase::Activating, ctx, None);
        ReleaseStore::activate(app, &artifact_name.release)?;

        self.phase(history, DeploymentPhase::Restarting, ctx, None);
        if let Err(error) = self.services.restart(app) {
            return self.rollback_after_failure(app, ctx, history, RipuhError::Message(format!("service restart failed: {error}")));
        }

        if let Err(error) = self.events.gate("deploy.post_activate", ctx) {
            return self.rollback_after_failure(app, ctx, history, error);
        }
        self.phase(history, DeploymentPhase::PostActivate, ctx, None);

        self.phase(history, DeploymentPhase::HealthChecking, ctx, None);
        let health = match self.health.check(app) {
            Ok(result) => result,
            Err(error) => {
                let message=format!("health check errored: {error}");
                let _ = self.events.observe("health.failed", ctx, Some(&message));
                return self.rollback_after_failure(app, ctx, history, RipuhError::Message(message));
            }
        };
        if !health.healthy {
            let _ = self.events.observe("health.failed", ctx, Some(&health.message));
            return self.rollback_after_failure(app, ctx, history, RipuhError::Message(format!("health check failed: {}", health.message)));
        }
        let _ = self.events.observe("health.passed", ctx, Some(&health.message));

        let state = AppRuntimeState {
            last_deployment_id: Some(ctx.deployment_id.to_string()),
            current_release: Some(artifact_name.release.to_string()),
            previous_release: ctx.previous_release.as_ref().map(ToString::to_string),
            last_deployment_status: Some("success".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false,
            message: Some(health.message),
        };
        AppStateStore::new(self.paths.clone()).save(&app.name, &state)?;
        self.phase(history, DeploymentPhase::Succeeded, ctx, None);
        let _ = self.events.observe("deploy.succeeded", ctx, None);
        let _ = ReleaseStore::prune(app, ctx.previous_release.as_ref());
        Ok(DeploymentOutcome { deployment_id: ctx.deployment_id, release: ctx.release.clone(), previous_release: ctx.previous_release.clone(), rolled_back: false })
    }

    fn rollback_after_failure(&self, app: &AppConfig, ctx: &DeploymentContext, history: &DeploymentHistory, original: RipuhError) -> Result<DeploymentOutcome> {
        self.phase(history, DeploymentPhase::RollingBack, ctx, Some(&original.to_string()));
        let _ = self.events.observe("rollback.started", ctx, Some(&original.to_string()));
        let Some(previous) = &ctx.previous_release else {
            let stop_error = self.services.stop(app).err().map(|e| e.to_string());
            let clear_error = ReleaseStore::clear_current(app).err().map(|e| e.to_string());
            let cleanup = [stop_error, clear_error].into_iter().flatten().collect::<Vec<_>>().join("; ");
            let reason = if cleanup.is_empty() {
                "no previous release exists; failed release was stopped and deactivated".to_owned()
            } else {
                format!("no previous release exists and cleanup failed: {cleanup}")
            };
            return self.rollback_failed(app, ctx, history, &original, reason);
        };
        if let Err(error) = ReleaseStore::activate(app, previous) {
            return self.rollback_failed(app, ctx, history, &original, format!("failed to reactivate previous release '{previous}': {error}"));
        }
        if let Err(error) = self.services.restart(app) {
            return self.rollback_failed(app, ctx, history, &original, format!("failed to restart previous release '{previous}': {error}"));
        }
        let prior_health = match self.health.check(app) {
            Ok(result) => result,
            Err(error) => HealthResult { healthy: false, message: format!("health check errored: {error}") },
        };
        if !prior_health.healthy {
            return self.rollback_failed(app, ctx, history, &original, format!("rollback health verification failed: {}", prior_health.message));
        }
        let state = AppRuntimeState {
            last_deployment_id: Some(ctx.deployment_id.to_string()),
            current_release: Some(previous.to_string()), previous_release: Some(ctx.release.to_string()),
            last_deployment_status: Some("rolled_back".to_owned()), last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false, message: Some(original.to_string()),
        };
        let _ = AppStateStore::new(self.paths.clone()).save(&app.name, &state);
        self.phase(history, DeploymentPhase::RolledBack, ctx, Some(&original.to_string()));
        let _ = self.events.observe("rollback.succeeded", ctx, Some(&original.to_string()));
        Err(RipuhError::Message(format!("deployment failed and was rolled back to {previous}: {original}")))
    }


    fn rollback_failed(&self, app: &AppConfig, ctx: &DeploymentContext, history: &DeploymentHistory, original: &RipuhError, reason: String) -> Result<DeploymentOutcome> {
        let current_release = ReleaseStore::current_release(app).ok().flatten().map(|release| release.to_string());
        let message = format!("new release failed: {original}; {reason}");
        let state = AppRuntimeState {
            last_deployment_id: Some(ctx.deployment_id.to_string()),
            current_release,
            previous_release: Some(ctx.release.to_string()),
            last_deployment_status: Some("rollback_failed".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: true,
            message: Some(message.clone()),
        };
        let _ = AppStateStore::new(self.paths.clone()).save(&app.name, &state);
        self.phase(history, DeploymentPhase::RollbackFailed, ctx, Some(&reason));
        let _ = self.events.observe("rollback.failed", ctx, Some(&reason));
        Err(RipuhError::Message(format!("deployment failed ({original}) and rollback failed: {reason}")))
    }

    pub fn rollback(&self, app_name: &AppName, target: Option<&ReleaseId>) -> Result<ReleaseId> {
        let _lock = FileLock::acquire(self.paths.locks_dir.join(format!("app-{app_name}.lock")))?;
        let app = self.registry.load(app_name)?;
        let current = ReleaseStore::current_release(&app)?;
        let target = match target {
            Some(v) => v.clone(),
            None => {
                let state = AppStateStore::new(self.paths.clone()).load(app_name)?;
                state.previous_release.as_deref().map(ReleaseId::parse).transpose()?.or_else(|| {
                    ReleaseStore::list(&app).ok().and_then(|v| v.into_iter().find(|r| Some(&r.id) != current.as_ref()).map(|r| r.id))
                }).ok_or_else(|| RipuhError::Validation(format!("no rollback release available for {app_name}")))?
            }
        };
        if current.as_ref() == Some(&target) { return Err(RipuhError::Validation(format!("release '{target}' is already current"))); }
        if !ReleaseStore::release_path(&app, &target).is_dir() {
            return Err(RipuhError::Validation(format!("release '{target}' does not exist for {app_name}")));
        }

        let ctx = DeploymentContext {
            deployment_id: Uuid::new_v4(),
            app: app_name.clone(),
            release: target.clone(),
            previous_release: current.clone(),
            artifact: None,
        };
        let history = DeploymentHistory::new(self.paths.history_dir.join("deployments.jsonl"));
        self.phase(&history, DeploymentPhase::RollingBack, &ctx, Some("manual rollback requested"));
        let _ = self.events.observe("rollback.started", &ctx, Some("manual rollback requested"));

        ReleaseStore::activate(&app, &target)?;
        if let Err(error) = self.services.restart(&app) {
            return self.restore_after_manual_rollback_failure(
                &app,
                current.as_ref(),
                &target,
                &ctx,
                &history,
                format!("service restart failed: {error}"),
            );
        }

        let health = match self.health.check(&app) {
            Ok(result) => result,
            Err(error) => HealthResult { healthy: false, message: format!("health check errored: {error}") },
        };
        if !health.healthy {
            let _ = self.events.observe("health.failed", &ctx, Some(&health.message));
            return self.restore_after_manual_rollback_failure(
                &app,
                current.as_ref(),
                &target,
                &ctx,
                &history,
                format!("health check failed: {}", health.message),
            );
        }
        let _ = self.events.observe("health.passed", &ctx, Some(&health.message));

        let state = AppRuntimeState {
            last_deployment_id: None,
            current_release: Some(target.to_string()),
            previous_release: current.map(|v| v.to_string()),
            last_deployment_status: Some("manual_rollback".to_owned()),
            last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false,
            message: Some(health.message),
        };
        AppStateStore::new(self.paths.clone()).save(app_name, &state)?;
        self.phase(&history, DeploymentPhase::RolledBack, &ctx, Some("manual rollback succeeded"));
        let _ = self.events.observe("rollback.succeeded", &ctx, Some("manual rollback succeeded"));
        Ok(target)
    }

    fn restore_after_manual_rollback_failure(
        &self,
        app: &AppConfig,
        previous_current: Option<&ReleaseId>,
        attempted_target: &ReleaseId,
        ctx: &DeploymentContext,
        history: &DeploymentHistory,
        original_reason: String,
    ) -> Result<ReleaseId> {
        let store = AppStateStore::new(self.paths.clone());
        let Some(previous_current) = previous_current else {
            let stop_error = self.services.stop(app).err().map(|e| e.to_string());
            let clear_error = ReleaseStore::clear_current(app).err().map(|e| e.to_string());
            let recovery = [stop_error, clear_error].into_iter().flatten().collect::<Vec<_>>().join("; ");
            let message = if recovery.is_empty() {
                format!("manual rollback target '{attempted_target}' failed ({original_reason}); no previous current release exists")
            } else {
                format!("manual rollback target '{attempted_target}' failed ({original_reason}); no previous current release exists and cleanup failed: {recovery}")
            };
            let state = AppRuntimeState {
                last_deployment_id: None,
                current_release: ReleaseStore::current_release(app).ok().flatten().map(|v| v.to_string()),
                previous_release: Some(attempted_target.to_string()),
                last_deployment_status: Some("manual_rollback_failed".to_owned()),
                last_deployment_unix_time: Some(AppStateStore::now()),
                degraded: true,
                message: Some(message.clone()),
            };
            let _ = store.save(&app.name, &state);
            self.phase(history, DeploymentPhase::RollbackFailed, ctx, Some(&message));
            let _ = self.events.observe("rollback.failed", ctx, Some(&message));
            return Err(RipuhError::Message(message));
        };

        let restore_result = ReleaseStore::activate(app, previous_current)
            .and_then(|_| self.services.restart(app))
            .and_then(|_| {
                let health = self.health.check(app)?;
                if health.healthy {
                    Ok(health.message)
                } else {
                    Err(RipuhError::Message(format!("restored release health check failed: {}", health.message)))
                }
            });

        match restore_result {
            Ok(restored_health) => {
                let message = format!("manual rollback target '{attempted_target}' failed ({original_reason}); restored '{previous_current}' successfully: {restored_health}");
                let state = AppRuntimeState {
                    last_deployment_id: None,
                    current_release: Some(previous_current.to_string()),
                    previous_release: Some(attempted_target.to_string()),
                    last_deployment_status: Some("manual_rollback_reverted".to_owned()),
                    last_deployment_unix_time: Some(AppStateStore::now()),
                    degraded: false,
                    message: Some(message.clone()),
                };
                let _ = store.save(&app.name, &state);
                self.phase(history, DeploymentPhase::RollbackFailed, ctx, Some(&message));
                let _ = self.events.observe("rollback.failed", ctx, Some(&message));
                Err(RipuhError::Message(message))
            }
            Err(recovery_error) => {
                let message = format!("manual rollback target '{attempted_target}' failed ({original_reason}); restoring '{previous_current}' also failed: {recovery_error}");
                let state = AppRuntimeState {
                    last_deployment_id: None,
                    current_release: ReleaseStore::current_release(app).ok().flatten().map(|v| v.to_string()),
                    previous_release: Some(attempted_target.to_string()),
                    last_deployment_status: Some("manual_rollback_failed".to_owned()),
                    last_deployment_unix_time: Some(AppStateStore::now()),
                    degraded: true,
                    message: Some(message.clone()),
                };
                let _ = store.save(&app.name, &state);
                self.phase(history, DeploymentPhase::RollbackFailed, ctx, Some(&message));
                let _ = self.events.observe("rollback.failed", ctx, Some(&message));
                Err(RipuhError::Message(message))
            }
        }
    }

    pub fn prune(&self, app_name: &AppName) -> Result<Vec<ReleaseId>> {
        let _lock = FileLock::acquire(self.paths.locks_dir.join(format!("app-{app_name}.lock")))?;
        let app = self.registry.load(app_name)?;
        ReleaseStore::prune(&app, None)
    }

    fn phase(&self, history: &DeploymentHistory, phase: DeploymentPhase, ctx: &DeploymentContext, message: Option<&str>) {
        let _ = history.append(ctx.deployment_id, &ctx.app, &ctx.release, phase.as_str(), message.map(ToOwned::to_owned));
    }
}

#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path).map_err(|e| io_error(path, e))?.permissions().mode();
    if mode & 0o111 == 0 { return Err(RipuhError::Validation(format!("configured entrypoint is not executable: {}", path.display()))); }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_executable(path: &Path) -> Result<()> {
    if path.is_file() { Ok(()) } else { Err(RipuhError::Validation(format!("configured entrypoint is not a file: {}", path.display()))) }
}
