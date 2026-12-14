use ripuh::app::{
    AppManager, AppName, AppRegistry, RawAppConfig, SystemdUnitRenderer, ValidationPolicy,
};
use ripuh::config::RipuhPaths;
use ripuh::platform::{ServiceManager, SystemdServiceManager};
use ripuh::privilege::PrivilegedServiceManager;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::path::PathBuf;

fn raw(paths: &RipuhPaths, name: &str) -> RawAppConfig {
    RawAppConfig {
        schema: 1,
        name: name.to_owned(),
        description: "Test application".to_owned(),
        install_root: paths.apps_root.join(name),
        entrypoint: PathBuf::from("bin/app"),
        service_user: AppName::parse(name).unwrap().service_user_name(),
        environment_file: paths.env_dir.join(format!("{name}.env")),
        keep_releases: 5,
        health: None,
    }
}

#[test]
fn app_name_rejects_shellish_input() {
    assert!(AppName::parse("good-app").is_ok());
    assert!(AppName::parse("bad;systemctl").is_err());
    assert!(AppName::parse("../bad").is_err());
    assert!(AppName::parse("Bad").is_err());
}

#[test]
fn long_app_names_get_stable_bounded_service_users() {
    let name = AppName::parse("this-is-a-very-long-application-name-for-ripuh").unwrap();
    let user = name.service_user_name();
    assert!(user.starts_with("ripuh-this-is-a-very-lo"));
    assert!(user.len() <= 32);
    assert_eq!(user, name.service_user_name());
}

#[test]
fn service_user_cannot_escape_ripuh_namespace() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let mut config = raw(&paths, "test-app");
    config.service_user = "root".to_owned();
    assert!(
        ValidationPolicy::production(&paths)
            .validate(config)
            .is_err()
    );
}

#[test]
fn config_rejects_entrypoint_traversal() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let mut config = raw(&paths, "test-app");
    config.entrypoint = PathBuf::from("../escape");
    assert!(
        ValidationPolicy::production(&paths)
            .validate(config)
            .is_err()
    );
}

#[test]
fn registry_round_trip_uses_isolated_paths() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    registry.register(raw(&paths, "test-app")).unwrap();
    let loaded = registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert_eq!(loaded.name.as_str(), "test-app");
    assert_eq!(loaded.entrypoint, std::path::PathBuf::from("bin/app"));
}

#[test]
fn registry_rejects_overlapping_install_roots() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    registry.register(raw(&paths, "first-app")).unwrap();
    let mut second = raw(&paths, "second-app");
    second.install_root = paths.apps_root.join("first-app/nested");
    assert!(registry.register(second).is_err());
}

#[test]
fn generated_unit_is_hardened_and_uses_launcher() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let config = ValidationPolicy::production(&paths)
        .validate(raw(&paths, "test-app"))
        .unwrap();
    let unit = SystemdUnitRenderer::render(&config);
    assert!(unit.contains("NoNewPrivileges=true"));
    assert!(unit.contains("PrivateTmp=true"));
    assert!(unit.contains("ExecStart=/usr/lib/ripuh/ripuh-host app-tracked test-app"));
    assert!(unit.contains("ExecStartPre=!/usr/lib/ripuh/ripuh-host run-begin test-app"));
    assert!(unit.contains("ExecStopPost=-!/usr/lib/ripuh/ripuh-host run-end test-app"));
    assert!(unit.contains("User=ripuh-test-app"));
}

#[test]
fn unit_store_refuses_to_clobber_unrelated_unit() {
    use ripuh::app::SystemdUnitStore;
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let config = ValidationPolicy::production(&paths)
        .validate(raw(&paths, "test-app"))
        .unwrap();
    fs::create_dir_all(&paths.systemd_unit_dir).unwrap();
    let unit_path = paths.systemd_unit_dir.join(config.service_name());
    fs::write(&unit_path, "[Unit]\nDescription=not-ripuh\n").unwrap();

    let runner = RecordingCommandRunner::default();
    let store = SystemdUnitStore::new(&runner, paths.systemd_unit_dir.clone());
    assert!(store.install(&config).is_err());
    assert_eq!(
        fs::read_to_string(unit_path).unwrap(),
        "[Unit]\nDescription=not-ripuh\n"
    );
    assert!(runner.calls().is_empty());
}

#[test]
fn systemd_manager_derives_service_name_without_shell() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let config = ValidationPolicy::production(&paths)
        .validate(raw(&paths, "test-app"))
        .unwrap();
    let runner = RecordingCommandRunner::default();
    SystemdServiceManager::new(&runner)
        .restart(&config)
        .unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].display(),
        "systemctl restart ripuh-test-app.service"
    );
}

#[test]
fn privileged_service_manager_uses_sudo_helper_for_non_root() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let config = ValidationPolicy::production(&paths)
        .validate(raw(&paths, "test-app"))
        .unwrap();
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"1000\n".to_vec()),
        CommandOutput::success(b"".to_vec()),
    ]);
    let services = PrivilegedServiceManager::with_privileged_binary(&runner, "/trusted/ripuh-priv");
    services.restart(&config).unwrap();
    let calls = runner.calls();
    assert_eq!(calls[0].display(), "id -u");
    assert_eq!(
        calls[1].display(),
        "sudo -- /trusted/ripuh-priv service restart test-app"
    );
}

#[test]
fn app_manager_orchestration_is_fakeable() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = AppRegistry::new(paths.clone());
    registry.register(raw(&paths, "test-app")).unwrap();
    let runner = RecordingCommandRunner::default();
    let manager = AppManager::new(registry, SystemdServiceManager::new(&runner));
    manager
        .restart(&AppName::parse("test-app").unwrap())
        .unwrap();
    assert_eq!(
        runner.calls()[0].display(),
        "systemctl restart ripuh-test-app.service"
    );
}

#[test]
fn health_config_rejects_lookalike_loopback_hosts() {
    use ripuh::app::HealthConfig;

    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let mut config = raw(&paths, "test-app");
    config.health = Some(HealthConfig {
        kind: "http".to_owned(),
        url: "http://localhost.evil.example/health".to_owned(),
        timeout_seconds: 5,
        attempts: 2,
        delay_seconds: 1,
    });
    assert!(
        ValidationPolicy::production(&paths)
            .validate(config)
            .is_err()
    );
}

#[test]
fn systemd_status_is_parsed_into_model() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let config = ValidationPolicy::production(&paths)
        .validate(raw(&paths, "test-app"))
        .unwrap();
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(
        b"ActiveState=active\nSubState=running\nUnitFileState=enabled\nMainPID=4242\n".to_vec(),
    )]);

    let status = SystemdServiceManager::new(&runner).status(&config).unwrap();
    assert_eq!(status.active_state, "active");
    assert_eq!(status.sub_state, "running");
    assert_eq!(status.unit_file_state, "enabled");
    assert_eq!(status.main_pid, Some(4242));
}

#[test]
fn privileged_install_orchestration_is_fake_backed_and_isolated() {
    use ripuh::privilege::PrivilegedOperations;
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::with_outputs([
        // UbuntuUserManager::exists
        CommandOutput::failure(1, b"no such user".to_vec()),
        // useradd
        CommandOutput::success(b"".to_vec()),
        // install private home
        CommandOutput::success(b"".to_vec()),
        // systemctl daemon-reload after unit install
        CommandOutput::success(b"".to_vec()),
        // systemctl enable after registry commit
        CommandOutput::success(b"".to_vec()),
    ]);

    PrivilegedOperations::new(&runner, paths.clone())
        .install_app(raw(&paths, "test-app"))
        .unwrap();

    assert!(paths.apps_dir.join("test-app.toml").is_file());
    assert!(
        paths
            .systemd_unit_dir
            .join("ripuh-test-app.service")
            .is_file()
    );
    assert!(paths.env_dir.join("test-app.env").is_file());
    assert!(paths.apps_root.join("test-app").is_dir());

    let calls = runner.calls();
    assert_eq!(calls[0].display(), "id -u ripuh-test-app");
    let home = paths.linux_homes_root().join("test-app");
    assert_eq!(calls[1].program(), "useradd");
    assert!(
        calls[1]
            .args_ref()
            .windows(2)
            .any(|pair| pair[0] == "--home-dir" && pair[1] == home.as_os_str())
    );
    assert_eq!(calls[2].program(), "install");
    assert!(calls[2].args_ref().iter().any(|arg| arg == "0700"));
    assert_eq!(calls[2].args_ref().last().unwrap(), home.as_os_str());
    assert_eq!(calls[3].display(), "systemctl daemon-reload");
    assert_eq!(
        calls[4].display(),
        "systemctl enable ripuh-test-app.service"
    );

    let unit = fs::read_to_string(paths.systemd_unit_dir.join("ripuh-test-app.service")).unwrap();
    assert!(unit.contains("ExecStart="));
    assert!(unit.contains("ExecStart=/usr/lib/ripuh/ripuh-host app-tracked test-app"));
    assert!(unit.contains("ExecStartPre=!/usr/lib/ripuh/ripuh-host run-begin test-app"));
    assert!(unit.contains("ExecStopPost=-!/usr/lib/ripuh/ripuh-host run-end test-app"));
}

#[test]
fn service_user_must_match_the_application_identity() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let mut config = raw(&paths, "test-app");
    config.service_user = "ripuh-other-app".to_owned();
    let error = ValidationPolicy::production(&paths)
        .validate(config)
        .unwrap_err();
    assert!(error.to_string().contains("not the derived identity"));
}

#[test]
fn unit_store_refuses_to_remove_a_replaced_unit() {
    use ripuh::app::SystemdUnitStore;
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let config = ValidationPolicy::production(&paths)
        .validate(raw(&paths, "test-app"))
        .unwrap();
    fs::create_dir_all(&paths.systemd_unit_dir).unwrap();
    let unit_path = paths.systemd_unit_dir.join(config.service_name());
    fs::write(&unit_path, "[Unit]\nDescription=replaced-by-someone-else\n").unwrap();

    let runner = RecordingCommandRunner::default();
    let store = SystemdUnitStore::new(&runner, paths.systemd_unit_dir.clone());
    assert!(store.remove(&config).is_err());
    assert!(unit_path.is_file());
    assert!(runner.calls().is_empty());
}

#[test]
fn production_privileged_client_uses_the_configured_trusted_helper_path() {
    use ripuh::privilege::PrivilegedClient;

    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"1000\n".to_vec()),
        CommandOutput::success(b"".to_vec()),
    ]);

    PrivilegedClient::production(&runner, &paths)
        .service_action("restart", "test-app")
        .unwrap();

    let calls = runner.calls();
    assert_eq!(calls[0].display(), "id -u");
    assert_eq!(
        calls[1].args_ref()[1].as_os_str(),
        paths.privileged_binary.as_os_str()
    );
}
