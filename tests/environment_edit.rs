//! Private environment editing and SSH terminal transport.
use ripuh::app::{AppName, EnvironmentReplacement, EnvironmentSnapshot};
use ripuh::dev::{AdminAccess, DevPaths, HostProfile, HostProfileName, HostRegistry, RipuhDev};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::platform::HostPlatform;
use ripuh::privilege::PrivilegedClient;
use ripuh::util::command::{CommandInput, CommandOutput, RecordingCommandRunner};

#[cfg(unix)]
fn fixture(root: &std::path::Path) -> (ripuh::config::RipuhPaths, AppName, std::path::PathBuf) {
    use ripuh::app::{AppRegistry, RawAppConfig};
    use ripuh::config::RipuhPaths;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let paths = RipuhPaths::isolated(root);
    let name = AppName::parse("example-api").unwrap();
    let file = paths.env_dir.join("custom/example.env");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "PORT=8080\nTOKEN=old-secret\n").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    AppRegistry::new(paths.clone()).register(RawAppConfig {
        schema: 1, name: name.to_string(), description: "example".into(),
        install_root: paths.apps_root.join(name.as_str()), entrypoint: "start".into(),
        service_user: name.service_user_name(), environment_file: file.clone(), keep_releases: 5, health: None,
    }).unwrap();
    (paths, name, file)
}

#[cfg(unix)]
#[test]
fn replacement_is_private_and_uses_registered_path_without_restarting() {
    use ripuh::privilege::PrivilegedOperations;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let (paths, name, file) = fixture(root.path());
    let runner = RecordingCommandRunner::default();
    let ops = PrivilegedOperations::new(&runner, paths.clone());
    let snapshot = ops.read_environment(&name).unwrap();
    assert_eq!(snapshot.text, "PORT=8080\nTOKEN=old-secret\n");
    let request = EnvironmentReplacement { revision: snapshot.revision, text: "PORT=8081\nTOKEN=new-secret\n".into() };
    ops.replace_environment(&name, &request).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), request.text);
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!paths.env_dir.join("example-api.env").exists());
    assert!(runner.calls().is_empty());
    let stale = ops.replace_environment(&name, &request).unwrap_err().to_string();
    assert!(stale.contains("changed since"));
    assert!(!stale.contains("new-secret"));
    assert_eq!(fs::read_to_string(file).unwrap(), request.text);
}

#[cfg(unix)]
#[test]
fn invalid_or_concurrent_edit_preserves_environment() {
    use ripuh::privilege::PrivilegedOperations;
    use std::fs;
    let root = tempfile::tempdir().unwrap();
    let (paths, name, file) = fixture(root.path());
    let runner = RecordingCommandRunner::default();
    let ops = PrivilegedOperations::new(&runner, paths.clone());
    let snapshot = ops.read_environment(&name).unwrap();
    let request = EnvironmentReplacement { revision: snapshot.revision.clone(), text: "LD_PRELOAD=never-print-this\n".into() };
    let error = ops.replace_environment(&name, &request).unwrap_err().to_string();
    assert!(error.contains("reserved"));
    assert!(!error.contains("never-print-this"));
    assert_eq!(fs::read_to_string(&file).unwrap(), snapshot.text);
    let lock = ripuh::util::lock::FileLock::acquire(paths.locks_dir.join(format!("app-{name}.lock"))).unwrap();
    let valid = EnvironmentReplacement { revision: snapshot.revision, text: String::new() };
    assert!(ops.replace_environment(&name, &valid).is_err());
    drop(lock);
    fs::write(&file, "PORT=9999\n").unwrap();
    assert!(ops.replace_environment(&name, &valid).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "PORT=9999\n");
}

#[cfg(unix)]
#[test]
fn refuses_insecure_files_links_and_missing_environment() {
    use ripuh::privilege::PrivilegedOperations;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let (paths, name, file) = fixture(root.path());
    let runner = RecordingCommandRunner::default();
    let ops = PrivilegedOperations::new(&runner, paths);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(ops.read_environment(&name).is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let linked = root.path().join("linked.env");
    fs::hard_link(&file, &linked).unwrap();
    assert!(ops.read_environment(&name).is_err());
    fs::remove_file(&file).unwrap();
    assert!(ops.read_environment(&name).is_err());
    symlink(&linked, &file).unwrap();
    assert!(ops.read_environment(&name).is_err());
    assert_eq!(fs::read_to_string(linked).unwrap(), "PORT=8080\nTOKEN=old-secret\n");
}

#[test]
fn privileged_client_never_includes_environment_in_arguments() {
    let snapshot = EnvironmentSnapshot { revision: "revision".into(), text: "TOKEN=private-fixture\n".into() };
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"1000\n".to_vec()),
        CommandOutput::success(serde_json::to_vec(&snapshot).unwrap()),
        CommandOutput::success(b"1000\n".to_vec()),
        CommandOutput::success(Vec::new()),
    ]);
    let client = PrivilegedClient::with_binary(&runner, "/usr/lib/ripuh/ripuh-priv");
    let read = client.read_environment("example-api").unwrap();
    assert_eq!(read.text, snapshot.text);
    client.replace_environment("example-api", &EnvironmentReplacement { revision: read.revision, text: "TOKEN=updated-secret\n".into() }).unwrap();
    let calls = runner.calls();
    assert_eq!(calls[1].program(), "sudo");
    assert!(calls[1].display().contains("read-environment example-api"));
    assert!(calls[1].stdin_ref().is_none());
    assert!(calls[3].display().contains("replace-environment example-api"));
    assert!(!calls[3].display().contains("updated-secret"));
    let Some(CommandInput::Bytes(bytes)) = calls[3].stdin_ref() else { panic!("expected private stdin"); };
    let payload: EnvironmentReplacement = serde_json::from_slice(bytes).unwrap();
    assert_eq!(payload.text, "TOKEN=updated-secret\n");
}

#[test]
fn remote_edit_uses_one_unprivileged_terminal_and_rejects_uploader_or_windows() {
    let root = tempfile::tempdir().unwrap();
    let paths = DevPaths::isolated(root.path());
    let host = HostProfileName::parse("example-remote").unwrap();
    let app = AppName::parse("example-api").unwrap();
    let identity = DeployIdentityName::parse("example-deploy").unwrap();
    let mut profile = HostProfile::new(&host, "192.0.2.10".into(), 22, &identity).unwrap();
    profile.platform = Some(HostPlatform::Linux);
    let registry = HostRegistry::new(paths.clone());
    registry.save(&profile).unwrap();
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    let access = AdminAccess { user: Some("admin".into()), ..Default::default() };
    dev.edit_environment(&host, &access, &app, false).unwrap();
    dev.edit_environment(&host, &access, &app, true).unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 2);
    for (call, expected) in calls.iter().zip(["exec /usr/local/bin/ripuh 'example-api' 'env' 'edit'", "exec /usr/local/bin/ripuh 'example-api' 'env' 'edit' '--restart-now'"]) {
        assert_eq!(call.program(), "ssh");
        assert!(call.args_ref().iter().any(|arg| arg == "-tt"));
        assert!(call.args_ref().iter().any(|arg| arg == "StrictHostKeyChecking=ask"));
        assert!(call.args_ref().iter().any(|arg| arg == "ForwardAgent=no"));
        assert_eq!(call.args_ref().last().unwrap().to_string_lossy(), expected);
        assert!(call.stdin_ref().is_none());
    }
    let deploy = AdminAccess { user: Some("deploy".into()), ..Default::default() };
    assert!(dev.edit_environment(&host, &deploy, &app, false).is_err());
    profile.platform = Some(HostPlatform::Windows);
    registry.save(&profile).unwrap();
    assert!(dev.edit_environment(&host, &access, &app, false).is_err());
    assert_eq!(runner.calls().len(), 2);
}

#[test]
fn help_is_offline_and_edit_requires_interactive_terminal() {
    use std::process::Command;
    for (binary, prefix) in [(env!("CARGO_BIN_EXE_ripuh"), vec!["example-api"]), (env!("CARGO_BIN_EXE_ripuhdev"), vec!["example-remote", "example-api"])] {
        let help = Command::new(binary).args(&prefix).args(["env", "edit", "--help"]).output().unwrap();
        assert!(help.status.success());
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(text.contains("--restart-now"));
        assert!(text.contains("KEY=VALUE"));
        assert!(text.contains("example-api"));
        // The remote CLI must fail before reading a profile or starting SSH.
        // Native Windows reports its explicit W6 platform limitation instead.
        let failure = Command::new(binary).args(&prefix).args(["env", "edit"]).output().unwrap();
        assert!(!failure.status.success());
        let error = String::from_utf8_lossy(&failure.stderr);
        assert!(error.contains("interactive terminal") || error.contains("W6"));
    }
}
