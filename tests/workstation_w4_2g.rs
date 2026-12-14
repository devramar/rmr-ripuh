//! Explicit version selection, native recovery, and conservative retention.
use ripuh::app::{AppConfig, AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::deployment::selection::{RunningVersion, SelectionPins};
use ripuh::deployment::{
    AppStateStore, AssumeHealthy, DeploymentEngine, NoopDeploymentEvents, ReleaseId, ReleaseStore,
};
use ripuh::platform::{LogOptions, ServiceManager, ServiceStatus};
use ripuh::util::lock::FileLock;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

struct Native {
    invocation: Mutex<String>,
    restarts: Mutex<Vec<String>>,
    outcomes: Mutex<VecDeque<bool>>,
    stopped: Mutex<bool>,
}
impl Default for Native {
    fn default() -> Self {
        Self {
            invocation: Mutex::new("original".into()),
            restarts: Mutex::new(Vec::new()),
            outcomes: Mutex::new(VecDeque::new()),
            stopped: Mutex::new(false),
        }
    }
}
impl ServiceManager for Native {
    fn status(&self, _: &AppConfig) -> ripuh::Result<ServiceStatus> {
        let stopped = *self.stopped.lock().unwrap();
        Ok(ServiceStatus {
            active_state: if stopped { "inactive" } else { "active" }.into(),
            sub_state: if stopped { "dead" } else { "running" }.into(),
            unit_file_state: "enabled".into(),
            main_pid: (!stopped).then_some(42),
        })
    }
    fn invocation_id(&self, _: &AppConfig) -> ripuh::Result<Option<String>> {
        Ok(Some(self.invocation.lock().unwrap().clone()))
    }
    fn observe_selected_invocation(
        &self,
        app: &AppConfig,
        _: &ReleaseId,
    ) -> ripuh::Result<Option<String>> {
        if *self.stopped.lock().unwrap() {
            Ok(None)
        } else {
            self.invocation_id(app)
        }
    }
    fn start(&self, _: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }
    fn stop(&self, _: &AppConfig) -> ripuh::Result<()> {
        *self.stopped.lock().unwrap() = true;
        Ok(())
    }
    fn restart(&self, app: &AppConfig) -> ripuh::Result<()> {
        let target = ReleaseStore::current_release(app)?.unwrap();
        let mut restarts = self.restarts.lock().unwrap();
        restarts.push(target.to_string());
        *self.invocation.lock().unwrap() = format!("invocation-{}", restarts.len());
        if self.outcomes.lock().unwrap().pop_front().unwrap_or(true) {
            *self.stopped.lock().unwrap() = false;
            Ok(())
        } else {
            Err(ripuh::RipuhError::Message(
                "simulated native restart failure".into(),
            ))
        }
    }
    fn enable(&self, _: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }
    fn disable(&self, _: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }
    fn logs(&self, _: &AppConfig, _: &LogOptions) -> ripuh::Result<()> {
        Ok(())
    }
}
fn id(name: &str) -> ReleaseId {
    ReleaseId::parse(name).unwrap()
}
fn fixture() -> (tempfile::TempDir, RipuhPaths, AppConfig) {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let name = AppName::parse("my-api").unwrap();
    let app = AppRegistry::new(paths.clone())
        .register(RawAppConfig {
            schema: 1,
            name: name.to_string(),
            description: String::new(),
            install_root: paths.apps_root.join(name.as_str()),
            entrypoint: PathBuf::from("app"),
            service_user: name.service_user_name(),
            environment_file: paths.env_dir.join("my-api.env"),
            keep_releases: 1,
            health: None,
        })
        .unwrap();
    for version in ["v1", "v2", "v3", "v4"] {
        let dir = ReleaseStore::release_path(&app, &id(version));
        fs::create_dir_all(&dir).unwrap();
        let entry = dir.join(&app.entrypoint);
        fs::write(&entry, version).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(entry, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    ReleaseStore::activate(&app, &id("v4")).unwrap();
    (temp, paths, app)
}

#[test]
fn multiple_deferred_selections_protect_all_candidates_until_restart() {
    let (_temp, paths, app) = fixture();
    let native = Native::default();
    let engine = DeploymentEngine::new(
        paths.clone(),
        &native,
        &AssumeHealthy,
        &NoopDeploymentEvents,
    );
    engine.set_version(&app.name, &id("v2"), false).unwrap();
    engine.set_version(&app.name, &id("v1"), false).unwrap();
    assert!(native.restarts.lock().unwrap().is_empty());
    assert_eq!(ReleaseStore::current_release(&app).unwrap(), Some(id("v1")));
    let pins = SelectionPins::load(&app).unwrap();
    assert!(
        matches!(pins.running(&app, &native, &native.status(&app).unwrap(), Some(&id("v1"))), RunningVersion::Inferred(r) if r == id("v4"))
    );
    assert_eq!(engine.prune(&app.name).unwrap(), vec![id("v3")]);
    for version in ["v1", "v2", "v4"] {
        assert!(ReleaseStore::release_path(&app, &id(version)).is_dir());
    }
    // Setting the already selected version with restart-now is not a no-op.
    engine.set_version(&app.name, &id("v1"), true).unwrap();
    assert_eq!(*native.restarts.lock().unwrap(), vec!["v1"]);
    assert!(!SelectionPins::load(&app).unwrap().protects(&id("v4")));
    assert_eq!(
        AppStateStore::new(paths)
            .load(&app.name)
            .unwrap()
            .previous_release
            .as_deref(),
        Some("v4")
    );
    assert_eq!(engine.prune(&app.name).unwrap(), vec![id("v2")]);
    assert!(ReleaseStore::release_path(&app, &id("v4")).is_dir());
}

#[test]
fn changed_native_invocation_does_not_guess_running_version_or_release_pins() {
    let (_temp, paths, app) = fixture();
    let native = Native::default();
    let engine = DeploymentEngine::new(paths, &native, &AssumeHealthy, &NoopDeploymentEvents);
    engine.set_version(&app.name, &id("v1"), false).unwrap();
    *native.invocation.lock().unwrap() = "auto-restart".into();
    let pins = SelectionPins::load(&app).unwrap();
    assert!(matches!(
        pins.running(
            &app,
            &native,
            &native.status(&app).unwrap(),
            Some(&id("v1"))
        ),
        RunningVersion::Unknown
    ));
    engine.prune(&app.name).unwrap();
    assert!(ReleaseStore::release_path(&app, &id("v4")).is_dir());
}

#[test]
fn failed_immediate_selection_restores_previous_running_release() {
    let (_temp, paths, app) = fixture();
    let native = Native::default();
    let engine = DeploymentEngine::new(
        paths.clone(),
        &native,
        &AssumeHealthy,
        &NoopDeploymentEvents,
    );
    engine.set_version(&app.name, &id("v1"), false).unwrap();
    native.outcomes.lock().unwrap().extend([false, true]);
    assert!(engine.set_version(&app.name, &id("v1"), true).is_err());
    assert_eq!(*native.restarts.lock().unwrap(), vec!["v1", "v4"]);
    assert_eq!(ReleaseStore::current_release(&app).unwrap(), Some(id("v4")));
    assert!(!AppStateStore::new(paths).load(&app.name).unwrap().degraded);
}

#[test]
fn failed_recovery_retains_pins_and_first_activation_failure_clears_selection() {
    let (_temp, paths, app) = fixture();
    let native = Native::default();
    let engine = DeploymentEngine::new(
        paths.clone(),
        &native,
        &AssumeHealthy,
        &NoopDeploymentEvents,
    );
    native.outcomes.lock().unwrap().extend([false, false]);
    assert!(engine.set_version(&app.name, &id("v2"), true).is_err());
    assert!(
        AppStateStore::new(paths.clone())
            .load(&app.name)
            .unwrap()
            .degraded
    );
    let pins = SelectionPins::load(&app).unwrap();
    assert!(pins.protects(&id("v2")) && pins.protects(&id("v4")));
    let (_temp2, paths2, app2) = fixture();
    ReleaseStore::clear_current(&app2).unwrap();
    let native2 = Native::default();
    native2.outcomes.lock().unwrap().push_back(false);
    let engine2 = DeploymentEngine::new(paths2, &native2, &AssumeHealthy, &NoopDeploymentEvents);
    assert!(engine2.set_version(&app2.name, &id("v1"), true).is_err());
    assert_eq!(ReleaseStore::current_release(&app2).unwrap(), None);
    assert!(*native2.stopped.lock().unwrap());
}

#[test]
fn invalid_target_busy_lock_and_invalid_pin_record_never_change_selection() {
    let (_temp, paths, app) = fixture();
    let native = Native::default();
    let engine = DeploymentEngine::new(
        paths.clone(),
        &native,
        &AssumeHealthy,
        &NoopDeploymentEvents,
    );
    assert!(engine.set_version(&app.name, &id("missing"), true).is_err());
    fs::remove_file(ReleaseStore::release_path(&app, &id("v1")).join(&app.entrypoint)).unwrap();
    assert!(engine.set_version(&app.name, &id("v1"), false).is_err());
    let lock = FileLock::acquire(paths.locks_dir.join(format!("app-{}.lock", app.name))).unwrap();
    assert!(engine.set_version(&app.name, &id("v2"), false).is_err());
    assert!(engine.prune(&app.name).is_err());
    let artifact = ripuh::deployment::ArtifactName {
        app: app.name.clone(),
        release: id("v5"),
        runtime: ripuh::deployment::host_runtime().to_owned(),
    };
    assert!(
        engine
            .deploy(
                &app.name,
                &artifact,
                &paths.staging_dir.join("not-read.tar.gz"),
                ""
            )
            .is_err()
    );
    drop(lock);
    fs::write(app.install_root.join("selection-pins.json"), "not json").unwrap();
    assert!(engine.set_version(&app.name, &id("v2"), false).is_err());
    assert!(engine.prune(&app.name).is_err());
    assert_eq!(ReleaseStore::current_release(&app).unwrap(), Some(id("v4")));
    assert!(native.restarts.lock().unwrap().is_empty());
}

#[test]
fn stopped_service_stays_stopped_on_deferred_selection() {
    let (_temp, paths, app) = fixture();
    let native = Native::default();
    *native.stopped.lock().unwrap() = true;
    let engine = DeploymentEngine::new(paths, &native, &AssumeHealthy, &NoopDeploymentEvents);
    engine.set_version(&app.name, &id("v2"), false).unwrap();
    assert!(*native.stopped.lock().unwrap());
    assert!(matches!(
        SelectionPins::load(&app).unwrap().running(
            &app,
            &native,
            &native.status(&app).unwrap(),
            Some(&id("v2"))
        ),
        RunningVersion::Stopped
    ));
}
