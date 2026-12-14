use ripuh::config::RipuhPaths;
use ripuh::deploy_keys::DeployKeyRegistry;
use ripuh::platform::UbuntuUserManager;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};

#[test]
fn updater_service_and_ssh_policy_are_locked_to_fixed_paths() {
    let paths = RipuhPaths::production();
    let service = ripuh::updater::systemd::render_service_unit(&paths);
    assert!(service.contains("User=updater"));
    assert!(service.contains("/usr/local/bin/ripuh updater process"));

    let authorized_keys = DeployKeyRegistry::new(paths.clone()).authorized_keys_path();
    let ssh = ripuh::updater::ssh::render_sshd_dropin(&paths, &authorized_keys);
    assert!(ssh.contains("Match User deploy"));
    assert!(ssh.contains("ChrootDirectory /srv/ripuh"));
    assert!(ssh.contains("ForceCommand internal-sftp -d /incoming"));
    assert!(ssh.contains("AllowTcpForwarding no"));
}

#[test]
fn named_system_user_creation_is_fakeable() {
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::failure(1, b"missing".to_vec()),
        CommandOutput::success(Vec::new()),
    ]);

    UbuntuUserManager::new(&runner)
        .ensure_named_system_user("updater", "/usr/sbin/nologin")
        .unwrap();

    let calls = runner.calls();
    assert_eq!(calls[0].display(), "id -u updater");
    assert_eq!(
        calls[1].display(),
        "useradd --system --no-create-home --user-group --shell /usr/sbin/nologin -- updater"
    );
}

#[test]
fn production_paths_include_all_bootstrap_roots() {
    let paths = RipuhPaths::production();
    assert_eq!(paths.state_root.to_string_lossy(), "/var/lib/ripuh");
    assert_eq!(paths.ingress_root.to_string_lossy(), "/srv/ripuh");
    assert_eq!(
        paths.privileged_binary.to_string_lossy(),
        "/usr/lib/ripuh/ripuh-priv"
    );
}
