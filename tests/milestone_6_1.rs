use ripuh::config::RipuhPaths;
use ripuh::deploy_keys::{DeployIdentityName, DeployKeyRegistry};
use ripuh::dev::{AdminAccess, DevPaths, HostProfileName, InitOptions, RemoteModules, RipuhDev};
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;
use tempfile::tempdir;

const KEY1: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGJha2VkZXBsb3ltZW50a2V5MTIzNDU2Nzg5MA== devramar";
const KEY2: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGFub3RoZXJkZXBsb3ltZW50a2V5MTIzNDU2Nw== other";

#[test]
fn named_deploy_keys_render_restricted_authorized_keys() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = DeployKeyRegistry::new(paths.clone());
    let dev = DeployIdentityName::parse("devramar").unwrap();
    let ci = DeployIdentityName::parse("sportsfix-ci").unwrap();

    registry.add_bytes(&dev, KEY1.as_bytes()).unwrap();
    registry.add_bytes(&ci, KEY2.as_bytes()).unwrap();

    let list = registry.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].identity.as_str(), "devramar");

    let rendered = fs::read_to_string(paths.ssh_dir.join("deploy_authorized_keys")).unwrap();
    assert!(rendered.contains(&format!("restrict {KEY1}")));
    assert!(rendered.contains(&format!("restrict {KEY2}")));

    registry.remove(&dev).unwrap();
    let rendered = fs::read_to_string(paths.ssh_dir.join("deploy_authorized_keys")).unwrap();
    assert!(!rendered.contains("devramar"));
    assert!(rendered.contains("sportsfix-ci") || rendered.contains("other"));
}

#[test]
fn deploy_identity_cannot_be_silently_replaced() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = DeployKeyRegistry::new(paths);
    let id = DeployIdentityName::parse("devramar").unwrap();

    registry.add_bytes(&id, KEY1.as_bytes()).unwrap();
    registry.add_bytes(&id, KEY1.as_bytes()).unwrap();
    assert!(registry.add_bytes(&id, KEY2.as_bytes()).is_err());
}

#[test]
fn host_profiles_round_trip_without_admin_credentials() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();

    dev.add_host(&host, "api.sportsfix.co".to_owned(), 22, &id)
        .unwrap();
    let profile = dev.host(&host).unwrap();
    assert_eq!(profile.default_identity, "devramar");
    assert_eq!(profile.deploy_user, "deploy");

    let text = fs::read_to_string(paths.host_file(&host)).unwrap();
    assert!(!text.contains("admin"));
    assert!(!text.contains("pem"));
}

#[test]
fn upload_uses_profile_identity_and_ready_marker_last() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(Vec::new()),
        CommandOutput::success(Vec::new()),
        CommandOutput::success(Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "api.sportsfix.co".to_owned(), 22, &id)
        .unwrap();
    install_fake_identity(&paths, &host, &id);

    let artifact = temp
        .path()
        .join("sportsfix-api_2026-10-16_0861_linux-x64.tar.gz");
    fs::write(&artifact, b"not inspected client-side beyond name/checksum").unwrap();
    let parsed = dev.upload(&host, &artifact, None).unwrap();
    assert_eq!(parsed.base(), "sportsfix-api_2026-10-16_0861_linux-x64");

    let calls = runner.calls();
    assert_eq!(calls.len(), 3);
    assert!(
        calls[0]
            .display()
            .contains("/incoming/payloads/sportsfix-api_2026-10-16_0861_linux-x64.tar.gz")
    );
    assert!(calls[1].display().contains(".tar.gz.sha256"));
    assert!(
        calls[2]
            .display()
            .contains("/incoming/ready/sportsfix-api_2026-10-16_0861_linux-x64.ready")
    );
}

#[test]
fn authorise_uses_one_time_admin_connection_then_tests_deploy_identity() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "10.0.0.5".to_owned(), 22, &id).unwrap();
    install_fake_identity(&paths, &host, &id);

    let admin_key = paths.private_key(&host, &id);
    let admin = AdminAccess {
        user: Some("usr-ramar".to_owned()),
        identity: Some(admin_key),
        ..Default::default()
    };
    dev.authorise(&host, None, &admin).unwrap();

    let calls = runner.calls();
    assert!(calls.iter().any(|call| {
        call.display()
            .contains("/usr/local/bin/ripuh deploy-keys add devramar")
    }));
    assert!(calls.last().unwrap().display().starts_with("sftp "));
}

#[test]
fn init_invokes_remote_install_with_explicit_identity() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "10.0.0.5".to_owned(), 22, &id).unwrap();
    install_fake_identity(&paths, &host, &id);

    let package = temp.path().join("ripuh_1.0.0_linux-x64.tar.gz");
    fs::write(&package, b"fake package bytes").unwrap();
    let admin = AdminAccess {
        user: Some("usr-ramar".to_owned()),
        ..Default::default()
    };
    dev.init(
        &host,
        "10.0.0.5".to_owned(),
        22,
        &id,
        &admin,
        InitOptions {
            server_package: Some(&package),
            skip_system_upgrade: true,
            ..Default::default()
        },
    )
    .unwrap();

    let calls = runner.calls();
    assert!(calls.iter().any(|call| {
        call.display().contains(
            "sudo ./INSTALL --deploy-authorized-key ../deploy.pub --deploy-identity devramar --skip-system-upgrade",
        )
    }));
}

#[test]
fn ssh_config_admin_alias_keeps_its_own_port_configuration() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "10.0.0.5".to_owned(), 2222, &id)
        .unwrap();
    install_fake_identity(&paths, &host, &id);

    let admin = AdminAccess {
        ssh_host: Some("sportsfix-prod-admin".to_owned()),
        ..Default::default()
    };
    dev.authorise(&host, None, &admin).unwrap();

    let calls = runner.calls();
    let first = calls.first().unwrap().display();
    assert!(first.starts_with("ssh sportsfix-prod-admin "));
    assert!(!first.contains("-p 2222"));
}

#[cfg(unix)]
#[test]
fn loose_private_key_permissions_are_rejected_before_connection() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "10.0.0.5".to_owned(), 22, &id).unwrap();
    install_fake_identity(&paths, &host, &id);

    let private = paths.private_key(&host, &id);
    fs::set_permissions(&private, fs::Permissions::from_mode(0o644)).unwrap();
    let error = dev.test(&host, None).unwrap_err().to_string();
    assert!(error.contains("expected 0600"));
    assert!(runner.calls().is_empty());
}

#[test]
fn admin_ssh_alias_cannot_be_an_ssh_option() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "10.0.0.5".to_owned(), 22, &id).unwrap();
    install_fake_identity(&paths, &host, &id);

    let admin = AdminAccess {
        ssh_host: Some("-oProxyCommand=evil".to_owned()),
        ..Default::default()
    };
    let error = dev.authorise(&host, None, &admin).unwrap_err().to_string();
    assert!(error.contains("invalid --admin-ssh-host"));
    assert!(runner.calls().is_empty());
}

#[test]
fn init_can_bootstrap_optional_edge_modules() {
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("sportsfix-prod").unwrap();
    let id = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "10.0.0.5".to_owned(), 22, &id).unwrap();
    install_fake_identity(&paths, &host, &id);

    let package = temp.path().join("ripuh_1.0.0_linux-x64.tar.gz");
    fs::write(&package, b"fake package bytes").unwrap();
    let admin = AdminAccess {
        user: Some("usr-ramar".to_owned()),
        ..Default::default()
    };
    let modules = RemoteModules {
        nginx: true,
        auto_tls: true,
        tls_email: Some("dev@example.test".to_owned()),
        ..Default::default()
    };
    dev.init(
        &host,
        "10.0.0.5".to_owned(),
        22,
        &id,
        &admin,
        InitOptions {
            server_package: Some(&package),
            skip_system_upgrade: true,
            modules,
        },
    )
    .unwrap();

    let calls = runner.calls();
    assert!(calls.iter().any(|call| {
        call.display()
            .contains("--nginx --auto-tls --email dev@example.test")
    }));
}

fn install_fake_identity(paths: &DevPaths, host: &HostProfileName, identity: &DeployIdentityName) {
    let directory = paths.host_keys_dir(host);
    fs::create_dir_all(&directory).unwrap();
    let private = paths.private_key(host, identity);
    let public = paths.public_key(host, identity);
    fs::write(&private, b"fake-private-key").unwrap();
    fs::write(&public, KEY1.as_bytes()).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&private, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn cloudflare_bootstrap_uses_private_stdin_and_cleans_up_after_failure() {
    use ripuh::util::command::CommandInput;
    let temp = tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let host = HostProfileName::parse("example-remote").unwrap();
    let id = DeployIdentityName::parse("example-deploy").unwrap();
    install_fake_identity(&paths, &host, &id);
    let package = temp.path().join("server.tar.gz");
    fs::write(&package, b"synthetic package").unwrap();
    let credential = temp.path().join("example-tunnel.json");
    let secret = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    fs::write(&credential, format!(r#"{{"AccountTag":"0123456789abcdef0123456789abcdef","TunnelID":"bc73ee8a-5f70-4ac7-9466-51201a93a915","TunnelSecret":"{secret}"}}"#)).unwrap();
    let admin = AdminAccess { user: Some("admin".into()), ..Default::default() };
    let options = InitOptions { server_package: Some(&package), skip_system_upgrade: true,
        modules: RemoteModules { cloudflare_credentials: Some(credential.clone()), ..Default::default() } };
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(Vec::new()), CommandOutput::success(Vec::new()),
        CommandOutput::success(Vec::new()), CommandOutput::success(Vec::new()),
        CommandOutput::failure(42, Vec::new()), CommandOutput::success(Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths.clone());
    assert!(dev.init(&host, "192.0.2.10".into(), 22, &id, &admin, options.clone()).is_err());
    assert!(!paths.host_file(&host).exists());
    let calls = runner.calls();
    assert_eq!(calls.len(), 6);
    assert!(matches!(calls[3].stdin_ref(), Some(CommandInput::Bytes(bytes)) if bytes == &ripuh::edge::read_tunnel_credentials(&credential).unwrap()));
    assert!(calls[3].display().contains("umask 077; set -C; cat >"));
    assert!(calls[4].display().contains("--cloudflare-credentials ../tunnel.json"));
    assert!(calls[5].display().contains("rm -rf /tmp/ripuh-bootstrap."));
    assert!(calls.iter().all(|call| !call.display().contains(secret)));
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    dev.init(&host, "192.0.2.10".into(), 22, &id, &admin, options.clone()).unwrap();
    assert!(paths.host_file(&host).is_file());
    assert!(!fs::read_to_string(paths.host_file(&host)).unwrap().contains(secret));
    let mut conflict = options.clone();
    conflict.modules.nginx = true;
    let count = runner.calls().len();
    assert!(dev.init(&host, "192.0.2.10".into(), 22, &id, &admin, conflict).is_err());
    fs::write(&credential, b"invalid").unwrap();
    assert!(dev.init(&host, "192.0.2.10".into(), 22, &id, &admin, options).is_err());
    assert_eq!(runner.calls().len(), count);
}
