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
            let mut state = AppStateStore::new(self.paths.clone()).load(app_name).unwrap_or_default();
            state.last_deployment_status = Some("failed".to_owned());
            state.last_deployment_unix_time = Some(AppStateStore::now());
            state.message = Some(error.to_string());
            let _ = AppStateStore::new(self.paths.clone()).save(app_name, &state);
        }
        result
    }

    fn deploy_inner(&self, app: &AppConfig, artifact_name: &ArtifactName, archive: &Path, checksum: &str, ctx: &DeploymentContext, history: &DeploymentHistory) -> Result<DeploymentOutcome> {
        self.phase(history, DeploymentPhase::ValidatingArtifact, ctx, None);
        let _inspected = inspect_artifact(archive, artifact_name, checksum)?;
        let _ = self.events.observe("artifact.validated", ctx, None);

        let staging = self.paths.staging_dir.join(ctx.deployment_id.to_string()).join("release");
        if let Some(parent) = staging.parent() { fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?; }
        self.phase(history, DeploymentPhase::Extracting, ctx, None);
        extract_artifact(archive, &staging)?;

        self.phase(history, DeploymentPhase::ValidatingRelease, ctx, None);
        let executable = staging.join(&app.entrypoint);
        let meta = fs::metadata(&executable).map_err(|e| io_error(&executable, e))?;
        if !meta.is_file() { return Err(RipuhError::Validation(format!("configured entrypoint missing from release: {}", app.entrypoint.display()))); }
        ensure_executable(&executable)?;

        self.phase(history, DeploymentPhase::Installing, ctx, None);
        let installed = ReleaseStore::install_staged(app, &artifact_name.release, &staging)?;
        if let Some(parent) = staging.parent() { let _ = fs::remove_dir(parent); }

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
            let _ = self.services.stop(app);
            let _ = ReleaseStore::clear_current(app);
            return Err(RipuhError::Message(format!("deployment failed and no previous release exists: {original}")));
        };
        ReleaseStore::activate(app, previous)?;
        self.services.restart(app)?;
        let prior_health = match self.health.check(app) {
            Ok(result) => result,
            Err(error) => HealthResult { healthy: false, message: format!("health check errored: {error}") },
        };
        if !prior_health.healthy {
            let state = AppRuntimeState {
                current_release: Some(previous.to_string()), previous_release: Some(ctx.release.to_string()),
                last_deployment_status: Some("rollback_failed".to_owned()), last_deployment_unix_time: Some(AppStateStore::now()),
                degraded: true, message: Some(format!("new release failed: {original}; rollback health failed: {}", prior_health.message)),
            };
            let _ = AppStateStore::new(self.paths.clone()).save(&app.name, &state);
            self.phase(history, DeploymentPhase::RollbackFailed, ctx, Some(&prior_health.message));
            let _ = self.events.observe("rollback.failed", ctx, Some(&prior_health.message));
            return Err(RipuhError::Message(format!("deployment failed ({original}) and rollback health verification failed: {}", prior_health.message)));
        }
        let state = AppRuntimeState {
            current_release: Some(previous.to_string()), previous_release: Some(ctx.release.to_string()),
            last_deployment_status: Some("rolled_back".to_owned()), last_deployment_unix_time: Some(AppStateStore::now()),
            degraded: false, message: Some(original.to_string()),
        };
        let _ = AppStateStore::new(self.paths.clone()).save(&app.name, &state);
        self.phase(history, DeploymentPhase::RolledBack, ctx, Some(&original.to_string()));
        let _ = self.events.observe("rollback.succeeded", ctx, Some(&original.to_string()));
        Err(RipuhError::Message(format!("deployment failed and was rolled back to {previous}: {original}")))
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
        ReleaseStore::activate(&app, &target)?;
        self.services.restart(&app)?;
        let health = match self.health.check(&app) {
            Ok(result) => result,
            Err(error) => HealthResult { healthy: false, message: format!("health check errored: {error}") },
        };
        if !health.healthy {
            if let Some(current) = current { let _ = ReleaseStore::activate(&app, &current); let _ = self.services.restart(&app); }
            return Err(RipuhError::Message(format!("rollback target '{target}' failed health check: {}", health.message)));
        }
        let state = AppRuntimeState {
            current_release: Some(target.to_string()), previous_release: current.map(|v| v.to_string()),
            last_deployment_status: Some("manual_rollback".to_owned()), last_deployment_unix_time: Some(AppStateStore::now()), degraded: false, message: None,
        };
        AppStateStore::new(self.paths.clone()).save(app_name, &state)?;
        Ok(target)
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
