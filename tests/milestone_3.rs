use flate2::Compression;
use flate2::write::GzEncoder;
use ripuh::app::{AppConfig, AppName, AppRegistry, HealthConfig, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::deployment::{
    AppStateStore, ArtifactName, DeploymentEngine, HealthChecker, HealthResult,
    NoopDeploymentEvents, ReleaseId, ReleaseStore, sha256_file,
};
use ripuh::platform::{LogOptions, ServiceManager, ServiceStatus};
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn raw(paths: &RipuhPaths) -> RawAppConfig {
    let app = AppName::parse("test-app").unwrap();
    RawAppConfig {
        schema: 1,
        name: "test-app".into(),
        description: String::new(),
        install_root: paths.apps_root.join("test-app"),
        entrypoint: PathBuf::from("app"),
        service_user: app.service_user_name(),
        environment_file: paths.env_dir.join("test-app.env"),
        keep_releases: 5,
        health: Some(HealthConfig {
            kind: "http".into(),
            url: "http://127.0.0.1:12345/health".into(),
            timeout_seconds: 1,
            attempts: 1,
            delay_seconds: 0,
        }),
    }
}

#[derive(Default)]
struct Services {
    actions: Mutex<Vec<&'static str>>,
}

impl ServiceManager for Services {
    fn status(&self, _app: &AppConfig) -> ripuh::Result<ServiceStatus> {
        Ok(ServiceStatus {
            active_state: "active".into(),
            sub_state: "running".into(),
            unit_file_state: "enabled".into(),
            main_pid: Some(1),
        })
    }

    fn start(&self, _app: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }

    fn stop(&self, _app: &AppConfig) -> ripuh::Result<()> {
        self.actions.lock().unwrap().push("stop");
        Ok(())
    }

    fn restart(&self, _app: &AppConfig) -> ripuh::Result<()> {
        self.actions.lock().unwrap().push("restart");
        Ok(())
    }

    fn enable(&self, _app: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }

    fn disable(&self, _app: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }

    fn logs(&self, _app: &AppConfig, _options: &LogOptions) -> ripuh::Result<()> {
        Ok(())
    }
}

struct SequencedHealth(Mutex<VecDeque<bool>>);

impl SequencedHealth {
    fn new(values: impl IntoIterator<Item = bool>) -> Self {
        Self(Mutex::new(values.into_iter().collect()))
    }
}

impl HealthChecker for SequencedHealth {
    fn check(&self, _app: &AppConfig) -> ripuh::Result<HealthResult> {
        let healthy = self.0.lock().unwrap().pop_front().unwrap_or(true);
        Ok(HealthResult {
            healthy,
            message: if healthy { "ok" } else { "broken" }.into(),
        })
    }
}

fn artifact(path: &Path, version: &str) {
    let file = fs::File::create(path).unwrap();
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let manifest = serde_json::json!({
        "schema": 1,
        "application": "test-app",
        "version": version,
        "createdUtc": "2026-10-16T00:00:00Z",
        "runtime": ripuh::deployment::host_runtime(),
        "configuration": "Release",
    });

    for (name, bytes, mode) in [
        (
            "artifact.json",
            serde_json::to_vec(&manifest).unwrap(),
            0o644,
        ),
        ("app", b"#!/bin/sh\nexit 0\n".to_vec(), 0o755),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder
            .append_data(&mut header, name, Cursor::new(bytes))
            .unwrap();
    }

    builder.finish().unwrap();
}

fn artifact_for(temp: &tempfile::TempDir, version: &str) -> (PathBuf, ArtifactName) {
    let runtime = ripuh::deployment::host_runtime();
    let path = temp
        .path()
        .join(format!("test-app_{version}_{runtime}.tar.gz"));
    artifact(&path, version);
    let name = ArtifactName::from_archive_path(&path).unwrap();
    (path, name)
}

#[test]
fn broken_release_rolls_back_to_previous_healthy_release() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let config = registry.register(raw(&paths)).unwrap();
    #[cfg(windows)]
    fs::create_dir_all(ReleaseStore::releases_dir(&config)).unwrap();
    #[cfg(not(windows))]
    let _ = config;

    let (first, first_name) = artifact_for(&temp, "v1");
    let (second, second_name) = artifact_for(&temp, "v2");
    let services = Services::default();
    let health = SequencedHealth::new([true, false, true]);
    let events = NoopDeploymentEvents;
    let engine = DeploymentEngine::new(paths.clone(), &services, &health, &events);

    engine
        .deploy(
            &first_name.app,
            &first_name,
            &first,
            &sha256_file(&first).unwrap(),
        )
        .unwrap();
    assert!(
        engine
            .deploy(
                &second_name.app,
                &second_name,
                &second,
                &sha256_file(&second).unwrap(),
            )
            .is_err()
    );

    let config = registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert_eq!(
        ReleaseStore::current_release(&config)
            .unwrap()
            .unwrap()
            .as_str(),
        "v1"
    );
    assert_eq!(
        services.actions.lock().unwrap().as_slice(),
        &["restart", "restart", "restart"]
    );

    let state = AppStateStore::new(paths).load(&config.name).unwrap();
    assert_eq!(state.last_deployment_status.as_deref(), Some("rolled_back"));
    assert!(!state.degraded);
}

#[test]
fn installed_release_id_cannot_be_deployed_twice() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let config = registry.register(raw(&paths)).unwrap();
    #[cfg(windows)]
    fs::create_dir_all(ReleaseStore::releases_dir(&config)).unwrap();
    let (archive, name) = artifact_for(&temp, "v1");
    let services = Services::default();
    let health = SequencedHealth::new([true]);
    let events = NoopDeploymentEvents;
    let engine = DeploymentEngine::new(paths, &services, &health, &events);
    let digest = sha256_file(&archive).unwrap();
    engine.deploy(&name.app, &name, &archive, &digest).unwrap();
    assert!(engine.deploy(&name.app, &name, &archive, &digest).is_err());
    assert_eq!(
        ReleaseStore::current_release(&config).unwrap(),
        Some(name.release)
    );
    assert_eq!(services.actions.lock().unwrap().as_slice(), &["restart"]);
}

#[test]
fn failed_manual_rollback_restores_previous_current_release() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let config = registry.register(raw(&paths)).unwrap();
    #[cfg(windows)]
    fs::create_dir_all(ReleaseStore::releases_dir(&config)).unwrap();
    #[cfg(not(windows))]
    let _ = config;

    let (first, first_name) = artifact_for(&temp, "v1");
    let (second, second_name) = artifact_for(&temp, "v2");

    // v1 deploy, v2 deploy, manual rollback target fails health, restored v2 is healthy.
    let services = Services::default();
    let health = SequencedHealth::new([true, true, false, true]);
    let events = NoopDeploymentEvents;
    let engine = DeploymentEngine::new(paths.clone(), &services, &health, &events);

    engine
        .deploy(
            &first_name.app,
            &first_name,
            &first,
            &sha256_file(&first).unwrap(),
        )
        .unwrap();
    engine
        .deploy(
            &second_name.app,
            &second_name,
            &second,
            &sha256_file(&second).unwrap(),
        )
        .unwrap();

    let v1 = ReleaseId::parse("v1").unwrap();
    assert!(engine.rollback(&first_name.app, Some(&v1)).is_err());

    let config = registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert_eq!(
        ReleaseStore::current_release(&config)
            .unwrap()
            .unwrap()
            .as_str(),
        "v2"
    );

    let state = AppStateStore::new(paths).load(&config.name).unwrap();
    assert_eq!(
        state.last_deployment_status.as_deref(),
        Some("manual_rollback_reverted")
    );
    assert!(!state.degraded);
    assert_eq!(
        services.actions.lock().unwrap().as_slice(),
        &["restart", "restart", "restart", "restart"]
    );
}

#[test]
fn broken_first_release_is_stopped_deactivated_and_marked_degraded() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let config = registry.register(raw(&paths)).unwrap();
    #[cfg(windows)]
    fs::create_dir_all(ReleaseStore::releases_dir(&config)).unwrap();
    #[cfg(not(windows))]
    let _ = config;

    let (first, first_name) = artifact_for(&temp, "v1");
    let services = Services::default();
    let health = SequencedHealth::new([false]);
    let events = NoopDeploymentEvents;
    let engine = DeploymentEngine::new(paths.clone(), &services, &health, &events);

    assert!(
        engine
            .deploy(
                &first_name.app,
                &first_name,
                &first,
                &sha256_file(&first).unwrap(),
            )
            .is_err()
    );

    let config = registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert!(ReleaseStore::current_release(&config).unwrap().is_none());

    let state = AppStateStore::new(paths).load(&config.name).unwrap();
    assert_eq!(
        state.last_deployment_status.as_deref(),
        Some("rollback_failed")
    );
    assert!(state.degraded);
    assert_eq!(
        services.actions.lock().unwrap().as_slice(),
        &["restart", "stop"]
    );
}

#[test]
fn state_write_failure_after_activation_restores_previous_release() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let config = registry.register(raw(&paths)).unwrap();
    #[cfg(windows)]
    fs::create_dir_all(ReleaseStore::releases_dir(&config)).unwrap();
    let (first, first_name) = artifact_for(&temp, "v1");
    let (second, second_name) = artifact_for(&temp, "v2");
    let services = Services::default();
    let health = SequencedHealth::new([true, true, true]);
    let engine = DeploymentEngine::new(paths.clone(), &services, &health, &NoopDeploymentEvents);
    engine
        .deploy(
            &first_name.app,
            &first_name,
            &first,
            &sha256_file(&first).unwrap(),
        )
        .unwrap();
    let state = paths.state_dir.join("test-app.json");
    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap();
    assert!(
        engine
            .deploy(
                &second_name.app,
                &second_name,
                &second,
                &sha256_file(&second).unwrap()
            )
            .is_err()
    );
    assert_eq!(
        ReleaseStore::current_release(&config)
            .unwrap()
            .unwrap()
            .as_str(),
        "v1"
    );
    assert_eq!(
        services.actions.lock().unwrap().as_slice(),
        &["restart", "restart", "restart"]
    );
}

#[test]
fn extracted_releases_do_not_depend_on_global_staging() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let config = registry.register(raw(&paths)).unwrap();
    // The global staging path is deliberately unusable as a directory. The
    // engine receives an already-stabilised archive and must extract locally.
    fs::create_dir_all(paths.staging_dir.parent().unwrap()).unwrap();
    fs::write(&paths.staging_dir, b"not a directory").unwrap();
    let (archive, name) = artifact_for(&temp, "v1");
    let services = Services::default();
    let health = SequencedHealth::new([true]);
    let engine = DeploymentEngine::new(paths, &services, &health, &NoopDeploymentEvents);
    engine
        .deploy(&name.app, &name, &archive, &sha256_file(&archive).unwrap())
        .unwrap();
    let releases = ReleaseStore::releases_dir(&config);
    assert!(releases.join("v1/app").is_file());
    assert_eq!(fs::read_dir(&releases).unwrap().count(), 1);
    assert_eq!(
        ReleaseStore::current_release(&config).unwrap(),
        Some(name.release)
    );
}

#[test]
fn failed_release_validation_cleans_destination_staging() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    let mut definition = raw(&paths);
    definition.entrypoint = PathBuf::from("missing-entrypoint");
    let config = registry.register(definition).unwrap();
    let (archive, name) = artifact_for(&temp, "v1");
    let services = Services::default();
    let health = SequencedHealth::new([true]);
    let engine = DeploymentEngine::new(paths, &services, &health, &NoopDeploymentEvents);
    assert!(
        engine
            .deploy(&name.app, &name, &archive, &sha256_file(&archive).unwrap())
            .is_err()
    );
    assert_eq!(
        fs::read_dir(ReleaseStore::releases_dir(&config))
            .unwrap()
            .count(),
        0
    );
    assert!(ReleaseStore::current_release(&config).unwrap().is_none());
    assert!(services.actions.lock().unwrap().is_empty());
}
