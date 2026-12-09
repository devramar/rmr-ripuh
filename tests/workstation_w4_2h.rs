//! Execution records are bound to native invocations, not the mutable selection marker.
use ripuh::app::{
    AppConfig, AppName, AppRegistry, RawAppConfig, SystemdUnitRenderer, SystemdUnitStore, runtime,
};
use ripuh::config::RipuhPaths;
use ripuh::deployment::{
    ReleaseId, ReleaseStore,
    execution::{self, Outcome},
};
use ripuh::util::command::RecordingCommandRunner;
use std::{fs, path::PathBuf};

const ONE: &str = "1234567890abcdef1234567890abcdef";
const TWO: &str = "234567890abcdef1234567890abcdef1";
fn id(s: &str) -> ReleaseId {
    ReleaseId::parse(s).unwrap()
}
fn fixture() -> (tempfile::TempDir, RipuhPaths, AppConfig) {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let name = AppName::parse("test-app").unwrap();
    let app = AppRegistry::new(paths.clone())
        .register(RawAppConfig {
            schema: 1,
            name: name.to_string(),
            description: String::new(),
            install_root: paths.apps_root.join(name.as_str()),
            entrypoint: PathBuf::from("app"),
            service_user: name.service_user_name(),
            environment_file: paths.env_dir.join("test-app.env"),
            keep_releases: 1,
            health: None,
        })
        .unwrap();
    for version in ["v1", "v2", "v3"] {
        let dir = ReleaseStore::release_path(&app, &id(version));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("app"), version).unwrap();
    }
    ReleaseStore::activate(&app, &id("v1")).unwrap();
    (temp, paths, app)
}

#[test]
fn invocation_binding_survives_deferred_selection_and_stale_stop() {
    let (_temp, _, app) = fixture();
    assert!(execution::last(&app, &id("v3")).unwrap().is_none());
    execution::installed(&app, &id("v2")).unwrap();
    assert_eq!(
        execution::last(&app, &id("v2")).unwrap().unwrap().outcome,
        Outcome::NotYetRun
    );
    execution::begin(&app, ONE).unwrap();
    ReleaseStore::activate(&app, &id("v2")).unwrap();
    let bound = execution::bound_release(&app, ONE).unwrap().unwrap();
    assert_eq!(bound, id("v1"));
    assert_eq!(
        runtime::resolve_release(&app, &bound).unwrap().directory,
        ReleaseStore::release_path(&app, &id("v1"))
    );
    execution::finish(&app, ONE, "exit-code", "exited", "7").unwrap();
    let failed = execution::last(&app, &id("v1")).unwrap().unwrap();
    assert_eq!(failed.outcome, Outcome::Failed);
    assert_eq!(failed.exit_code, Some(7));
    execution::begin(&app, TWO).unwrap();
    execution::finish(&app, ONE, "success", "exited", "0").unwrap();
    assert_eq!(execution::last(&app, &id("v1")).unwrap().unwrap(), failed);
    assert_eq!(execution::bound_release(&app, TWO).unwrap(), Some(id("v2")));
    execution::finish(&app, TWO, "success", "killed", "TERM").unwrap();
    let stopped = execution::last(&app, &id("v2")).unwrap().unwrap();
    assert_eq!(stopped.outcome, Outcome::Stopped);
    assert_eq!(stopped.exit_code, None);
    assert!(execution::bound_release(&app, TWO).unwrap().is_none());
}

#[test]
fn success_failure_unknown_and_invalid_identity() {
    let (_temp, _, app) = fixture();
    assert!(execution::begin(&app, "bad").is_err());
    execution::begin(&app, ONE).unwrap();
    execution::finish(&app, ONE, "success", "exited", "0").unwrap();
    assert_eq!(
        execution::last(&app, &id("v1")).unwrap().unwrap().outcome,
        Outcome::Succeeded
    );
    execution::begin(&app, TWO).unwrap();
    execution::finish(&app, TWO, "", "", "").unwrap();
    assert_eq!(
        execution::last(&app, &id("v1")).unwrap().unwrap().outcome,
        Outcome::Unknown
    );
}

#[test]
fn prune_removes_only_pruned_release_summary() {
    let (_temp, _, app) = fixture();
    for version in ["v1", "v2", "v3"] {
        execution::installed(&app, &id(version)).unwrap();
    }
    assert_eq!(
        ReleaseStore::prune(&app, Some(&id("v2"))).unwrap(),
        vec![id("v3")]
    );
    assert!(execution::last(&app, &id("v3")).unwrap().is_none());
    assert!(execution::last(&app, &id("v2")).unwrap().is_some());
    assert!(execution::last(&app, &id("v1")).unwrap().is_some());
}

#[test]
fn upgrade_only_replaces_owned_unit_without_restart() {
    let (_temp, paths, app) = fixture();
    let runner = RecordingCommandRunner::default();
    let store = SystemdUnitStore::new(&runner, paths.systemd_unit_dir.clone());
    let path = store.path_for(&app.name);
    fs::create_dir_all(&paths.systemd_unit_dir).unwrap();
    fs::write(&path, SystemdUnitRenderer::render_legacy(&app)).unwrap();
    store.migrate_execution_tracking(&app).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        SystemdUnitRenderer::render(&app)
    );
    assert_eq!(runner.calls().len(), 1);
    assert_eq!(runner.calls()[0].display(), "systemctl daemon-reload");
    store.migrate_execution_tracking(&app).unwrap();
    assert_eq!(runner.calls().len(), 1);
    fs::write(&path, SystemdUnitRenderer::render_legacy(&app)).unwrap();
    fs::create_dir_all(app.environment_file.parent().unwrap()).unwrap();
    fs::write(&app.environment_file, "LD_PRELOAD=untrusted.so\n").unwrap();
    assert!(store.migrate_execution_tracking(&app).is_err());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        SystemdUnitRenderer::render_legacy(&app)
    );
    assert_eq!(runner.calls().len(), 1);
    fs::write(&path, "# custom unit\n").unwrap();
    assert!(store.migrate_execution_tracking(&app).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "# custom unit\n");
}

#[test]
fn automatic_restart_preserves_last_completed_outcome_until_next_completion() {
    let (_temp, _, app) = fixture();
    let release = id("v1");
    execution::installed(&app, &release).unwrap();
    execution::begin(&app, ONE).unwrap();
    assert_eq!(
        execution::bound_release(&app, ONE).unwrap(),
        Some(release.clone())
    );
    assert_eq!(
        execution::last(&app, &release).unwrap().unwrap().outcome,
        Outcome::NotYetRun
    );
    execution::finish(&app, ONE, "exit-code", "exited", "7").unwrap();
    let failed = execution::last(&app, &release).unwrap().unwrap();
    assert_eq!(failed.outcome, Outcome::Failed);
    assert_eq!(failed.exit_code, Some(7));
    execution::begin(&app, TWO).unwrap();
    assert_eq!(
        execution::bound_release(&app, TWO).unwrap(),
        Some(release.clone())
    );
    assert_eq!(
        execution::last(&app, &release).unwrap(),
        Some(failed.clone())
    );
    // A delayed stop from the previous invocation cannot change the summary.
    execution::finish(&app, ONE, "success", "exited", "0").unwrap();
    assert_eq!(execution::last(&app, &release).unwrap(), Some(failed));
    execution::finish(&app, TWO, "success", "exited", "0").unwrap();
    let completed = execution::last(&app, &release).unwrap().unwrap();
    assert_eq!(completed.outcome, Outcome::Succeeded);
    assert_eq!(completed.exit_code, Some(0));
    assert!(execution::bound_release(&app, TWO).unwrap().is_none());
}

#[test]
fn legacy_running_summary_is_unknown_but_binding_remains_usable() {
    let (_temp, _, app) = fixture();
    let release = id("v1");
    execution::installed(&app, &release).unwrap();
    execution::begin(&app, ONE).unwrap();
    // Reproduce the old writer which copied the live binding into history.
    fs::copy(
        app.install_root.join("execution-current.json"),
        app.install_root.join("execution-history/v1.json"),
    )
    .unwrap();
    assert!(execution::last(&app, &release).unwrap().is_none());
    assert_eq!(
        execution::bound_release(&app, ONE).unwrap(),
        Some(release.clone())
    );
    execution::finish(&app, ONE, "exit-code", "exited", "7").unwrap();
    assert_eq!(
        execution::last(&app, &release).unwrap().unwrap().exit_code,
        Some(7)
    );
}
