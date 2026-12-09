//! W4.2e: non-mutating preflight, service transactions and retired health policy.
use ripuh::app::{
    AppName, AppRegistry, HealthConfig, RawAppConfig, SystemdUnitStore, validate_environment_input,
};
use ripuh::config::RipuhPaths;
use ripuh::platform::HostPlatform;
use ripuh::privilege::PrivilegedOperations;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;
use std::path::PathBuf;

fn raw(paths: &RipuhPaths, name: &str) -> RawAppConfig {
    RawAppConfig {
        schema: 1,
        name: name.into(),
        description: "service".into(),
        install_root: paths.apps_root.join(name),
        entrypoint: PathBuf::from(name),
        service_user: AppName::parse(name).unwrap().service_user_name(),
        environment_file: paths.env_dir.join(format!("{name}.env")),
        keep_releases: 5,
        health: None,
    }
}

#[test]
fn preflight_does_not_provision_and_rejects_duplicate_and_retired_policy() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(temp.path(), HostPlatform::Linux);
    let registry = AppRegistry::new(paths.clone());
    let config = raw(&paths, "my-api");
    registry.validate_new(config.clone()).unwrap();
    assert!(!paths.apps_dir.exists());
    assert!(!config.install_root.exists());
    let mut legacy = config.clone();
    legacy.health = Some(HealthConfig {
        kind: "http".into(),
        url: "http://127.0.0.1:8080/health".into(),
        timeout_seconds: 1,
        attempts: 1,
        delay_seconds: 0,
    });
    assert!(
        registry
            .validate_new(legacy.clone())
            .unwrap_err()
            .to_string()
            .contains("retired")
    );
    // Legacy registered TOML remains readable, but no health policy is exposed.
    fs::create_dir_all(&paths.apps_dir).unwrap();
    let name = AppName::parse("my-api").unwrap();
    fs::write(
        registry.config_path(&name),
        toml::to_string_pretty(&legacy).unwrap(),
    )
    .unwrap();
    assert!(registry.load(&name).unwrap().health.is_none());
    assert!(registry.validate_new(config).is_err());
}

#[test]
fn environment_validation_never_echoes_values() {
    assert!(
        validate_environment_input("# comment\nPORT=8080\nJAVA_TOOL_OPTIONS=-Xmx256m\n").is_ok()
    );
    assert!(
        validate_environment_input("A=one\nA=secret-fixture\n")
            .unwrap_err()
            .to_string()
            .contains("duplicate")
    );
    assert!(
        !validate_environment_input("A=one\nA=secret-fixture\n")
            .unwrap_err()
            .to_string()
            .contains("secret-fixture")
    );
    assert!(validate_environment_input("not-an-assignment").is_err());
    for key in [
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "GLIBC_TUNABLES",
        "INVOCATION_ID",
        "EXIT_STATUS",
    ] {
        let error = validate_environment_input(&format!("{key}=secret-fixture\n"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("reserved"));
        assert!(!error.contains("secret-fixture"));
    }
}

#[test]
fn provisioning_failure_removes_new_config_unit_and_environment() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(temp.path(), HostPlatform::Linux);
    let config = raw(&paths, "my-api");
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::failure(1, b"missing".to_vec()), // user lookup
        CommandOutput::success(Vec::new()),             // useradd
        CommandOutput::success(Vec::new()),             // home install
        CommandOutput::success(Vec::new()),             // daemon reload
        CommandOutput::failure(1, b"enable failed".to_vec()),
        CommandOutput::success(Vec::new()), // disable
        CommandOutput::success(Vec::new()), // remove unit reload
        CommandOutput::success(Vec::new()), // userdel
    ]);
    let result = PrivilegedOperations::new(&runner, paths.clone())
        .install_app_with_environment(config.clone(), Some("PORT=8080\n"));
    assert!(result.is_err());
    assert!(!config.install_root.exists());
    assert!(!config.environment_file.exists());
    assert!(!paths.apps_dir.join("my-api.toml").exists());
    assert!(!paths.systemd_unit_dir.join("ripuh-my-api.service").exists());
    assert!(
        runner
            .calls()
            .iter()
            .any(|call| call.program() == "userdel")
    );
}

#[test]
fn configuration_edit_preserves_storage_and_replaces_owned_unit() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(temp.path(), HostPlatform::Linux);
    let registry = AppRegistry::new(paths.clone());
    let old = raw(&paths, "my-api");
    let installed = registry.register(old.clone()).unwrap();
    let runner = RecordingCommandRunner::default();
    let units = SystemdUnitStore::new(&runner, paths.systemd_unit_dir.clone());
    units.install(&installed).unwrap();
    let mut changed = old;
    changed.description = "updated".into();
    changed.keep_releases = 8;
    let operations = PrivilegedOperations::new(&runner, paths.clone());
    operations.configure_app(changed.clone()).unwrap();
    assert_eq!(registry.load(&installed.name).unwrap().keep_releases, 8);
    assert!(
        fs::read_to_string(units.path_for(&installed.name))
            .unwrap()
            .contains("updated")
    );
    changed.install_root = paths.apps_root.join("other");
    assert!(operations.configure_app(changed).is_err());
}
