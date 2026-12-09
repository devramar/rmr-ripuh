//! Typed administrator transport and private transfer regression tests.

use ripuh::app::AppName;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{
    AdminAccess, AdminRequest, ApplicationRequest, DevPaths, HostProfile, HostProfileName,
    HostRegistry, RipuhDev,
};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandInput, CommandOutput, CommandSpec, RecordingCommandRunner};
use std::fs;
use std::path::Path;

fn setup(root: &Path, platform: Option<HostPlatform>) -> (DevPaths, HostProfileName) {
    let paths = DevPaths::isolated(root.join("config"));
    let host = HostProfileName::parse("test-host").unwrap();
    let identity = DeployIdentityName::parse("dev-pc").unwrap();
    let mut profile = HostProfile::new(&host, "192.0.2.10".to_owned(), 2222, &identity).unwrap();
    profile.platform = platform;
    HostRegistry::new(paths.clone()).save(&profile).unwrap();
    (paths, host)
}

fn access() -> AdminAccess {
    AdminAccess {
        user: Some("admin".to_owned()),
        ..Default::default()
    }
}

fn app(operation: ApplicationRequest) -> AdminRequest {
    AdminRequest::Application {
        app: AppName::parse("my-api").unwrap(),
        operation,
    }
}

fn remote(spec: &CommandSpec) -> String {
    spec.args_ref()
        .last()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn typed_operations_use_admin_endpoint_and_native_cli() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    let requests = [
        (AdminRequest::Doctor, "'doctor'", true),
        (AdminRequest::List, "'list'", false),
        (app(ApplicationRequest::Status), "'my-api' 'status'", false),
        (app(ApplicationRequest::Start), "'my-api' 'start'", true),
        (app(ApplicationRequest::Stop), "'my-api' 'stop'", true),
        (app(ApplicationRequest::Restart), "'my-api' 'restart'", true),
        (app(ApplicationRequest::Enable), "'my-api' 'enable'", true),
        (app(ApplicationRequest::Disable), "'my-api' 'disable'", true),
        (
            AdminRequest::Template {
                app: AppName::parse("my-api").unwrap(),
            },
            "'template' 'my-api'",
            false,
        ),
        (
            AdminRequest::Remove {
                app: AppName::parse("my-api").unwrap(),
            },
            "'remove' 'my-api'",
            true,
        ),
        (app(ApplicationRequest::Config), "'my-api' 'config'", false),
        (
            app(ApplicationRequest::Validate),
            "'my-api' 'validate'",
            false,
        ),
        (
            app(ApplicationRequest::VersionList),
            "'my-api' 'version' 'list'",
            true,
        ),
        (
            app(ApplicationRequest::VersionCurrent),
            "'my-api' 'version' 'current'",
            true,
        ),
        (
            app(ApplicationRequest::VersionSet {
                release: ripuh::deployment::ReleaseId::parse("v1").unwrap(),
                restart_now: true,
            }),
            "'my-api' 'version' 'set' 'v1' '--restart-now'",
            true,
        ),
    ];
    for (request, expected, elevated) in &requests {
        dev.administer(&host, &access(), request, true).unwrap();
        let calls = runner.calls();
        let spec = calls.last().unwrap();
        assert_eq!(spec.program(), "ssh");
        assert!(spec.args_ref().iter().any(|v| v == "admin@192.0.2.10"));
        assert!(spec.args_ref().iter().any(|v| v == "2222"));
        assert!(spec.args_ref().iter().any(|v| v == "ForwardAgent=no"));
        assert!(
            spec.args_ref()
                .iter()
                .any(|v| v == "ClearAllForwardings=yes")
        );
        assert!(spec.args_ref().iter().any(|v| v == "ControlPath=none"));
        assert!(
            spec.args_ref()
                .iter()
                .any(|v| v == "StrictHostKeyChecking=ask")
        );
        assert!(remote(spec).ends_with(*expected));
        assert_eq!(remote(spec).contains("sudo -v || exit 77"), *elevated);
        assert_eq!(spec.args_ref().iter().any(|v| v == "-tt"), *elevated);
        assert!(spec.stdin_ref().is_none());
        assert!(!spec.display().contains("deploy@"));
    }
    assert_eq!(runner.calls().len(), requests.len());
}

#[test]
fn stored_references_and_overrides_are_used_but_not_persisted_implicitly() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    let key = root.path().join("admin's key");
    fs::write(&key, "private fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    dev.store_credentials(&host, "admin".to_owned(), &key)
        .unwrap();
    let key = key.canonicalize().unwrap();
    dev.administer(&host, &AdminAccess::default(), &AdminRequest::List, false)
        .unwrap();
    dev.administer(
        &host,
        &AdminAccess {
            user: Some("other".to_owned()),
            ..Default::default()
        },
        &AdminRequest::List,
        false,
    )
    .unwrap();
    let calls = runner.calls();
    assert!(calls[0].args_ref().iter().any(|v| v == "admin@192.0.2.10"));
    assert!(calls[1].args_ref().iter().any(|v| v == "other@192.0.2.10"));
    for spec in calls {
        assert!(spec.args_ref().iter().any(|v| v == key.as_os_str()));
        assert!(spec.args_ref().iter().any(|v| v == "IdentitiesOnly=yes"));
        assert!(!remote(&spec).contains("private fixture"));
    }
    assert_eq!(
        dev.host(&host).unwrap().credentials.admin.unwrap().user,
        "admin"
    );
}

#[test]
fn logs_preserve_arguments_and_capture_does_not_buffer_follow() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(Vec::new()),
        CommandOutput::success(b"name = 'my-api'\n".to_vec()),
    ]);
    let dev = RipuhDev::new(&runner, paths);
    let request = app(ApplicationRequest::Logs {
        follow: true,
        lines: Some(20),
        since: Some("now'; $(touch /tmp/never)".to_owned()),
    });
    assert!(
        dev.capture_administration(&host, &access(), &request)
            .is_err()
    );
    assert!(runner.calls().is_empty());
    dev.administer(&host, &access(), &request, false).unwrap();
    let calls = runner.calls();
    let command = remote(&calls[0]);
    assert!(command.starts_with("sudo -n -v || exit 77; exec sudo -n -- /usr/local/bin/ripuh "));
    assert!(
        command.contains("'--follow' '--lines' '20' '--since=now'\"'\"'; $(touch /tmp/never)'")
    );
    assert!(calls[0].args_ref().iter().any(|v| v == "-T"));
    let output = dev
        .capture_administration(&host, &access(), &app(ApplicationRequest::Config))
        .unwrap();
    assert_eq!(output.stdout.as_slice(), b"name = 'my-api'\n");
    assert!(runner.calls()[1].args_ref().iter().any(|v| v == "-T"));
}

#[test]
fn ssh_and_elevation_failures_have_distinct_status_and_no_retry() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    for (code, stderr, message) in [
        (
            255,
            "Permission denied (publickey).",
            "Authentication failed",
        ),
        (
            255,
            "Host key verification failed.",
            "host-key verification failed",
        ),
        (255, "Connection refused", "SSH connection failed"),
        (77, "", "elevation failed"),
        (42, "", "exit 42"),
        (130, "", "exit 130"),
    ] {
        let runner = RecordingCommandRunner::with_outputs([CommandOutput::failure(
            code,
            stderr.as_bytes().to_vec(),
        )]);
        let dev = RipuhDev::new(&runner, paths.clone());
        let error = dev
            .administer(&host, &access(), &AdminRequest::Doctor, false)
            .unwrap_err();
        assert!(error.to_string().contains(message));
        assert!(
            matches!(error, ripuh::RipuhError::RemoteAdministration { code: actual, .. } if actual == code)
        );
        assert_eq!(runner.calls().len(), 1);
    }
}

#[test]
fn unsupported_windows_and_unsafe_scopes_are_rejected_before_mutation() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Windows));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    assert!(
        dev.administer(&host, &access(), &AdminRequest::Doctor, true)
            .unwrap_err()
            .to_string()
            .contains("W6")
    );
    assert!(runner.calls().is_empty());
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    let dev = RipuhDev::new(&runner, paths.clone());
    assert!(
        dev.administer(
            &host,
            &AdminAccess {
                user: Some("deploy".to_owned()),
                ..Default::default()
            },
            &AdminRequest::List,
            false
        )
        .is_err()
    );
    let request = AdminRequest::Application {
        app: AppName::parse("uninstall").unwrap(),
        operation: ApplicationRequest::Start,
    };
    assert!(dev.administer(&host, &access(), &request, true).is_err());
    assert!(AppName::parse("my-api;touch /tmp/never").is_err());
    let deployment_key = paths.private_key(&host, &DeployIdentityName::parse("dev-pc").unwrap());
    fs::create_dir_all(deployment_key.parent().unwrap()).unwrap();
    fs::write(&deployment_key, "fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&deployment_key, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(
        dev.administer(
            &host,
            &AdminAccess {
                identity: Some(deployment_key),
                ..access()
            },
            &AdminRequest::List,
            false
        )
        .unwrap_err()
        .to_string()
        .contains("deployment key")
    );
    assert!(runner.calls().is_empty());
}

#[test]
fn legacy_profiles_probe_without_saving_and_auth_failure_does_not_fallback() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), None);
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"Linux\n".to_vec()),
        CommandOutput::success(Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths.clone());
    dev.administer(&host, &access(), &AdminRequest::List, false)
        .unwrap();
    assert_eq!(remote(&runner.calls()[0]), "uname -s");
    assert_eq!(dev.host(&host).unwrap().platform, None);
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::failure(
        255,
        b"Permission denied (publickey).".to_vec(),
    )]);
    let dev = RipuhDev::new(&runner, paths);
    assert_eq!(
        dev.administer(&host, &access(), &AdminRequest::List, false)
            .unwrap_err()
            .to_string(),
        "Authentication failed"
    );
    assert_eq!(runner.calls().len(), 1);
}

#[test]
fn config_transfer_uses_private_stdin_and_cleans_up_after_success_or_failure() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    let source = root.path().join("config with spaces; test.toml");
    let contents = b"name = 'my-api'\n# private fixture\n";
    fs::write(&source, contents).unwrap();
    for fail in [false, true] {
        let registration = if fail {
            CommandOutput::failure(42, b"failed".to_vec())
        } else {
            CommandOutput::success(Vec::new())
        };
        let runner = RecordingCommandRunner::with_outputs([
            CommandOutput::success(Vec::new()),
            CommandOutput::success(Vec::new()),
            registration,
            CommandOutput::success(Vec::new()),
        ]);
        let dev = RipuhDev::new(&runner, paths.clone());
        let result = dev.register_from_config(
            &host,
            &access(),
            &AppName::parse("my-api").unwrap(),
            &source,
            true,
        );
        assert_eq!(result.is_err(), fail);
        let calls = runner.calls();
        assert_eq!(calls.len(), 4);
        assert!(remote(&calls[0]).starts_with("umask 077; mkdir -m 700 -- '/tmp/ripuh-admin."));
        assert!(remote(&calls[1]).starts_with("umask 077; set -C; cat > "));
        assert!(remote(&calls[1]).contains("sha256sum -c --status"));
        assert_eq!(
            calls[1].stdin_ref(),
            Some(&CommandInput::Bytes(contents.to_vec()))
        );
        assert!(calls[1].args_ref().iter().any(|v| v == "-T"));
        assert!(remote(&calls[2]).contains("'add' 'my-api' '--from' '/tmp/ripuh-admin."));
        assert!(remote(&calls[3]).contains("rmdir -- '/tmp/ripuh-admin."));
        for call in calls {
            assert!(!call.display().contains("private fixture"));
            assert!(!call.display().contains("config with spaces"));
        }
    }
    // Failure to create the private directory must not trigger cleanup of it.
    let runner =
        RecordingCommandRunner::with_outputs([CommandOutput::failure(1, b"exists".to_vec())]);
    let dev = RipuhDev::new(&runner, paths.clone());
    assert!(
        dev.register_from_config(
            &host,
            &access(),
            &AppName::parse("my-api").unwrap(),
            &source,
            true
        )
        .is_err()
    );
    assert_eq!(runner.calls().len(), 1);
    // An interrupted transfer must skip registration but still attempt cleanup.
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(Vec::new()),
        CommandOutput::failure(255, b"Connection closed".to_vec()),
        CommandOutput::success(Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths);
    assert!(
        dev.register_from_config(
            &host,
            &access(),
            &AppName::parse("my-api").unwrap(),
            &source,
            true
        )
        .is_err()
    );
    assert_eq!(runner.calls().len(), 3);
    assert!(remote(&runner.calls()[2]).contains("rmdir --"));
}

#[cfg(unix)]
#[test]
fn process_runner_preserves_child_failure_when_stdin_closes_early() {
    use ripuh::util::command::{CommandRunner, ProcessCommandRunner};
    let output = ProcessCommandRunner
        .run(
            &CommandSpec::new("sh")
                .args([
                    "-c",
                    "printf 'Permission denied (publickey).' >&2; exit 255",
                ])
                .stdin_bytes(vec![1_u8; 1024 * 1024]),
        )
        .unwrap();
    assert_eq!(output.code, Some(255));
    assert!(output.stderr_string().contains("Permission denied"));
}

#[cfg(unix)]
#[test]
fn cli_propagates_ssh_exit_status_and_streamed_output() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let root = tempfile::tempdir().unwrap();
    let config_home = root.path().join("xdg");
    let paths = DevPaths::isolated(config_home.join("ripuh"));
    let host = HostProfileName::parse("test-host").unwrap();
    let mut profile = HostProfile::new(
        &host,
        "192.0.2.10".to_owned(),
        22,
        &DeployIdentityName::parse("dev-pc").unwrap(),
    )
    .unwrap();
    profile.platform = Some(HostPlatform::Linux);
    HostRegistry::new(paths).save(&profile).unwrap();
    let bin = root.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let ssh = bin.join("ssh");
    fs::write(&ssh, "#!/bin/sh\nprintf 'remote log line\\n'\nprintf 'Permission denied (publickey).\\n' >&2\nexit 255\n").unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ripuhdev"))
        .args([
            "test-host",
            "my-api",
            "logs",
            "--follow",
            "--admin-user",
            "admin",
        ])
        .env("XDG_CONFIG_HOME", &config_home)
        .env("PATH", &bin)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(255));
    assert!(String::from_utf8_lossy(&output.stdout).contains("remote log line"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Authentication failed"));
}

#[test]
fn service_preflight_never_elevates_and_environment_values_stay_out_of_argv() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), Some(HostPlatform::Linux));
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(Vec::new()),
        CommandOutput::success(Vec::new()),
        CommandOutput::success(Vec::new()),
        CommandOutput::success(b"name = 'my-api'\n".to_vec()),
        CommandOutput::success(Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths);
    let app = AppName::parse("my-api").unwrap();
    let config = b"name = 'my-api'\n";
    let env = b"TOKEN=secret-fixture\n";
    let output = dev
        .preflight_registration(&host, &access(), &app, config, Some(env))
        .unwrap();
    assert_eq!(output.stdout, config);
    let calls = runner.calls();
    assert_eq!(calls.len(), 5);
    assert_eq!(
        calls[2].stdin_ref(),
        Some(&CommandInput::Bytes(env.to_vec()))
    );
    assert!(remote(&calls[3]).contains("'preflight' 'my-api' '--from'"));
    assert!(remote(&calls[3]).contains("'--environment-from'"));
    assert!(!remote(&calls[3]).contains("sudo"));
    assert!(remote(&calls[4]).contains("app.env"));
    assert!(
        calls
            .iter()
            .all(|c| !c.display().contains("secret-fixture"))
    );
}
