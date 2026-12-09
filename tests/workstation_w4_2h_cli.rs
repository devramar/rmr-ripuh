//! W4.2h extension: native CLI parity and administrator login shells.
use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfile, HostProfileName, HostRegistry, RipuhDev};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn invoke(binary: &str, args: &[&str], root: &Path) -> Output {
    Command::new(binary)
        .args(args)
        .env("XDG_CONFIG_HOME", root)
        .env("APPDATA", root)
        .env_remove("HOME")
        .output()
        .unwrap()
}

#[test]
fn native_and_workstation_help_are_offline_and_contextual() {
    let root = tempfile::tempdir().unwrap();
    let native = env!("CARGO_BIN_EXE_ripuh");
    let workstation = env!("CARGO_BIN_EXE_ripuhdev");
    let scopes: &[&[&str]] = &[
        &["--help"],
        &["service", "--help"],
        &["service", "list", "--help"],
        &["service", "add", "--help"],
        &["service", "create", "--help"],
        &["service", "remove", "--help"],
        &["my-api", "--help"],
        &["my-api", "config", "--help"],
        &["my-api", "config", "show", "--help"],
        &["my-api", "config", "edit", "--help"],
        &["my-api", "upload", "--help"],
        &["my-api", "version", "set", "--help"],
        &["my-api", "logs", "--help"],
    ];
    for scope in scopes {
        let output = invoke(native, scope, root.path());
        assert!(
            output.status.success(),
            "{scope:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("Usage:"));
        let mut remote_scope = vec!["missing-server"];
        remote_scope.extend_from_slice(scope);
        let output = invoke(workstation, &remote_scope, root.path());
        assert!(
            output.status.success(),
            "{remote_scope:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("Usage:"));
    }
    for scope in [
        vec!["list", "--help"],
        vec!["add", "--help"],
        vec!["remove", "--help"],
        vec!["application", "service", "status", "--help"],
    ] {
        assert!(invoke(native, &scope, root.path()).status.success());
    }
    let output = invoke(
        workstation,
        &["missing-server", "ssh", "--help"],
        root.path(),
    );
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--admin-identity"));
    assert!(help.contains("--no-stored-credentials"));
    assert!(!root.path().join("ripuh").exists());
}

#[test]
fn shell_and_local_editor_commands_require_a_terminal() {
    let root = tempfile::tempdir().unwrap();
    let native = env!("CARGO_BIN_EXE_ripuh");
    for scope in [
        vec!["service", "create", "my-api"],
        vec!["service", "remove", "my-api"],
        vec!["my-api", "config", "edit"],
    ] {
        let output = invoke(native, &scope, root.path());
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("interactive terminal"));
    }
    let output = invoke(
        env!("CARGO_BIN_EXE_ripuhdev"),
        &["missing-server", "ssh"],
        root.path(),
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("interactive terminal"));
    let output = invoke(native, &["service", "create", "ssh"], root.path());
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("reserved"));
}

fn setup(root: &Path) -> (DevPaths, HostProfileName, PathBuf) {
    let paths = DevPaths::isolated(root.join("config"));
    let host = HostProfileName::parse("test-vm").unwrap();
    let profile = HostProfile::new(
        &host,
        "192.0.2.10".into(),
        2222,
        &DeployIdentityName::parse("dev-pc").unwrap(),
    )
    .unwrap();
    HostRegistry::new(paths.clone()).save(&profile).unwrap();
    let key = root.join("administrator key");
    fs::write(&key, b"test key fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    }
    (paths, host, key)
}

#[test]
fn login_shell_reuses_credentials_without_probe_remote_command_or_elevation() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host, key) = setup(root.path());
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    dev.store_credentials(&host, "admin".into(), &key).unwrap();
    dev.admin_shell(&host, &AdminAccess::default()).unwrap();
    dev.admin_shell(
        &host,
        &AdminAccess {
            user: Some("other".into()),
            port: Some(2200),
            ..Default::default()
        },
    )
    .unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 2);
    for call in &calls {
        assert_eq!(call.program(), "ssh");
        for option in [
            "-tt",
            "IdentitiesOnly=yes",
            "StrictHostKeyChecking=ask",
            "ControlPath=none",
            "ForwardAgent=no",
            "ForwardX11=no",
            "Tunnel=no",
            "ClearAllForwardings=yes",
            "RemoteCommand=none",
            "SessionType=default",
            "ForkAfterAuthentication=no",
            "StdinNull=no",
        ] {
            assert!(
                call.args_ref().iter().any(|arg| arg == option),
                "missing {option}"
            );
        }
        assert!(call.stdin_ref().is_none());
        assert!(!call.display().contains("sudo"));
        assert!(!call.display().contains("uname -s"));
        assert_eq!(call.args_ref()[call.args_ref().len() - 2], "--");
    }
    assert_eq!(calls[0].args_ref().last().unwrap(), "admin@192.0.2.10");
    assert_eq!(calls[1].args_ref().last().unwrap(), "other@192.0.2.10");
    assert!(calls[0].args_ref().iter().any(|arg| arg == "2222"));
    assert!(calls[1].args_ref().iter().any(|arg| arg == "2200"));
    assert!(
        calls[0]
            .args_ref()
            .iter()
            .any(|arg| arg == key.canonicalize().unwrap().as_os_str())
    );
    assert_eq!(
        dev.host(&host).unwrap().credentials.admin.unwrap().user,
        "admin"
    );
    assert_eq!(dev.host(&host).unwrap().platform, None);
}

#[test]
fn shell_rejects_deployment_identity_and_propagates_exit_codes() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host, key) = setup(root.path());
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::failure(77, Vec::new()),
        CommandOutput::failure(255, Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths.clone());
    dev.store_credentials(&host, "admin".into(), &key).unwrap();
    assert!(
        dev.admin_shell(
            &host,
            &AdminAccess {
                user: Some("deploy".into()),
                ..Default::default()
            }
        )
        .is_err()
    );
    let deployment = paths.private_key(&host, &DeployIdentityName::parse("dev-pc").unwrap());
    fs::create_dir_all(deployment.parent().unwrap()).unwrap();
    fs::write(&deployment, b"deployment fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&deployment, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(
        dev.admin_shell(
            &host,
            &AdminAccess {
                identity: Some(deployment),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        dev.admin_shell(
            &host,
            &AdminAccess {
                no_stored_credentials: true,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(runner.calls().is_empty());
    for code in [77, 255] {
        let error = dev.admin_shell(&host, &AdminAccess::default()).unwrap_err();
        assert!(
            matches!(&error, ripuh::RipuhError::RemoteAdministration { code: actual, .. } if *actual == code)
        );
        assert!(error.to_string().contains("SSH session exited"));
    }
    assert_eq!(runner.calls().len(), 2);
}

#[test]
fn reserved_new_names_do_not_make_legacy_configs_unreadable() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(root.path(), HostPlatform::Linux);
    let registry = AppRegistry::new(paths.clone());
    for value in ["service", "application", "ssh"] {
        let name = AppName::parse(value).unwrap();
        let raw = RawAppConfig {
            schema: 1,
            name: name.to_string(),
            description: String::new(),
            install_root: paths.apps_root.join(value),
            entrypoint: PathBuf::from(value),
            service_user: name.service_user_name(),
            environment_file: paths.env_dir.join(format!("{value}.env")),
            keep_releases: 5,
            health: None,
        };
        assert!(
            registry
                .validate_new(raw.clone())
                .unwrap_err()
                .to_string()
                .contains("reserved")
        );
        // Simulate an existing configuration from before the new namespaces.
        fs::create_dir_all(&paths.apps_dir).unwrap();
        fs::write(
            registry.config_path(&name),
            toml::to_string_pretty(&raw).unwrap(),
        )
        .unwrap();
        assert_eq!(registry.load(&name).unwrap().name, name);
    }
}
