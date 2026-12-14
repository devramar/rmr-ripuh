//! Cloudflare's first increment installs a private connector, not public routes.

use ripuh::config::RipuhPaths;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfile, HostProfileName, HostRegistry, RipuhDev};
use ripuh::edge::{CLOUDFLARE_SERVICE, EdgeHost, EdgeManager, EdgeProviderKind, EdgeRouteRegistry, RawEdgeRoute, TlsMode, install_cloudflare, load_provider_selection, read_tunnel_credentials};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandInput, CommandOutput, RecordingCommandRunner};
use std::{fs, path::Path};

const ID: &str = "bc73ee8a-5f70-4ac7-9466-51201a93a915";
// Synthetic test data only. Never use this as a real tunnel credential.
const SECRET: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
fn credential() -> Vec<u8> {
    format!(r#"{{"AccountTag":"0123456789abcdef0123456789abcdef","TunnelSecret":"{SECRET}","TunnelID":"{ID}","Endpoint":""}}"#).into_bytes()
}
fn preflight() -> Vec<CommandOutput> {
    vec![CommandOutput::failure(2, Vec::new()), CommandOutput::failure(2, Vec::new()), CommandOutput::failure(1, Vec::new())]
}
fn selected(paths: &RipuhPaths, provider: &str) {
    fs::create_dir_all(&paths.edge_dir).unwrap();
    fs::write(paths.edge_dir.join("provider.toml"), format!("schema = 1\nprovider = \"{provider}\"\n")).unwrap();
}
fn route() -> RawEdgeRoute {
    RawEdgeRoute { schema: 1, host: "api.example.test".into(), app: "my-api".into(), upstream: "http://127.0.0.1:8080".into(), tls: TlsMode::None }
}

#[test]
fn install_uses_private_credentials_and_deny_by_default_config() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    let runner = RecordingCommandRunner::with_outputs(preflight());
    install_cloudflare(&runner, &paths, &credential()).unwrap();
    let dir = paths.edge_dir.join("cloudflare");
    let stored = dir.join("credentials.json");
    let config = fs::read_to_string(dir.join("config.yml")).unwrap();
    assert!(config.contains(&format!("tunnel: {ID}")));
    assert!(config.contains("credentials-file: /run/credentials/ripuh-cloudflared.service/tunnel.json"));
    assert!(config.ends_with("ingress:\n  - service: http_status:404\n"));
    assert!(!config.contains(SECRET));
    let unit = fs::read_to_string(paths.systemd_unit_dir.join(CLOUDFLARE_SERVICE)).unwrap();
    for value in ["Type=notify", "DynamicUser=yes", "User=ripuh-cloudflared", "LoadCredential=tunnel.json:", "--no-autoupdate", "ProtectSystem=strict", "ProtectHome=yes"] { assert!(unit.contains(value)); }
    assert!(!unit.contains(SECRET));
    assert!(stored.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&stored).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert!(paths.module_marker("cloudflare").is_file());
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Cloudflare);
    let manager = EdgeManager::new(&runner, paths.clone());
    let status = manager.status().unwrap();
    assert!(status.provider_installed && status.provider_active);
    assert!(!status.nginx_installed && !status.auto_tls_installed);
    manager.test().unwrap();
    manager.reload().unwrap();
    let host = EdgeHost::parse("api.example.test").unwrap();
    assert!(manager.issue(&host).is_err());
    assert!(manager.renew(true).is_err());
    assert!(manager.put(route(), false).is_err());
    assert!(EdgeRouteRegistry::new(paths.clone()).list().unwrap().is_empty());
    let calls = runner.calls();
    assert!(calls.iter().any(|c| c.program() == "apt-get" && c.args_ref().iter().any(|a| a == "cloudflared")));
    assert!(calls.iter().any(|c| c.program() == "/usr/bin/cloudflared" && c.args_ref().iter().any(|a| a == "validate")));
    assert!(calls.iter().all(|c| !c.display().contains(SECRET) && !c.display().contains("certbot") && !c.display().contains("nginx")));
}

#[test]
fn invalid_credentials_and_foreign_state_fail_before_package_operations() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    let runner = RecordingCommandRunner::default();
    let invalid = format!(r#"{{"AccountTag":"{SECRET}","TunnelSecret":"bad","TunnelID":"{ID}"}}"#);
    let err = install_cloudflare(&runner, &paths, invalid.as_bytes()).unwrap_err();
    assert!(!err.to_string().contains(SECRET));
    assert!(install_cloudflare(&runner, &paths, b"not JSON").is_err());
    assert!(install_cloudflare(&runner, &paths, &vec![b'x'; 17 * 1024]).is_err());
    assert!(runner.calls().is_empty());
    assert!(!paths.edge_dir.exists());
    selected(&paths, "nginx");
    assert!(install_cloudflare(&runner, &paths, &credential()).is_err());
    assert!(runner.calls().is_empty());
    selected(&paths, "none");
    fs::create_dir_all(&paths.systemd_unit_dir).unwrap();
    let foreign = paths.systemd_unit_dir.join(CLOUDFLARE_SERVICE);
    fs::write(&foreign, b"foreign unit").unwrap();
    assert!(install_cloudflare(&runner, &paths, &credential()).is_err());
    assert_eq!(fs::read(&foreign).unwrap(), b"foreign unit");
    assert!(runner.calls().is_empty());
    fs::remove_file(foreign).unwrap();
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"existing static user".to_vec())]);
    assert!(install_cloudflare(&runner, &paths, &credential()).is_err());
    assert_eq!(runner.calls().len(), 1);
    let windows = RipuhPaths::isolated_for(root.path(), HostPlatform::Windows);
    let runner = RecordingCommandRunner::default();
    assert!(install_cloudflare(&runner, &windows, &credential()).is_err());
    assert!(runner.calls().is_empty());
}

#[test]
fn failed_activation_leaves_repairable_pending_selection_without_installed_marker() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    let mut outputs = preflight();
    // update, install, version, ingress validation, daemon-reload, then enable fails.
    outputs.extend((0..5).map(|_| CommandOutput::success(Vec::new())));
    outputs.push(CommandOutput::failure(1, b"start failed".to_vec()));
    let runner = RecordingCommandRunner::with_outputs(outputs);
    assert!(install_cloudflare(&runner, &paths, &credential()).is_err());
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Cloudflare);
    assert!(!paths.module_marker("cloudflare").exists());
    assert!(runner.calls().last().unwrap().display().contains("disable --now"));
    let status = EdgeManager::new(&runner, paths.clone()).status().unwrap();
    assert!(!status.provider_installed && !status.provider_active);
    install_cloudflare(&runner, &paths, &credential()).unwrap();
    assert!(paths.module_marker("cloudflare").is_file());
    let old = fs::read(paths.edge_dir.join("cloudflare/credentials.json")).unwrap();
    let altered = String::from_utf8(credential()).unwrap().replace(ID, "9b32ee8a-5f70-4ac7-9466-51201a93a915");
    let count = runner.calls().len();
    assert!(install_cloudflare(&runner, &paths, altered.as_bytes()).is_err());
    assert_eq!(runner.calls().len(), count);
    assert_eq!(fs::read(paths.edge_dir.join("cloudflare/credentials.json")).unwrap(), old);
}

#[test]
fn apt_failure_does_not_reserve_provider_or_write_credentials() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    let mut outputs = preflight();
    outputs.push(CommandOutput::failure(1, b"apt failed".to_vec()));
    let runner = RecordingCommandRunner::with_outputs(outputs);
    assert!(install_cloudflare(&runner, &paths, &credential()).is_err());
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::None);
    assert!(!paths.edge_dir.join("cloudflare").exists());
}

fn remote_setup(root: &Path) -> (DevPaths, HostProfileName) {
    let paths = DevPaths::isolated(root.join("ripuh"));
    let host = HostProfileName::parse("test-host").unwrap();
    let mut profile = HostProfile::new(&host, "192.0.2.10".into(), 22, &DeployIdentityName::parse("dev-pc").unwrap()).unwrap();
    profile.platform = Some(HostPlatform::Linux);
    HostRegistry::new(paths.clone()).save(&profile).unwrap();
    (paths, host)
}

#[test]
fn remote_import_keeps_secret_out_of_argv_and_cleans_up_on_install_failure() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = remote_setup(root.path());
    let source = root.path().join("credentials.json");
    fs::write(&source, credential()).unwrap();
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(Vec::new()), CommandOutput::success(Vec::new()), CommandOutput::failure(42, Vec::new()), CommandOutput::success(Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths);
    let access = AdminAccess { user: Some("admin".into()), ..Default::default() };
    let err = dev.install_cloudflare(&host, &access, &source, false).unwrap_err();
    assert!(matches!(err, ripuh::RipuhError::RemoteAdministration { code: 42, .. }));
    let calls = runner.calls();
    assert_eq!(calls.len(), 4);
    assert!(calls[0].display().contains("mkdir -m 700"));
    assert!(matches!(calls[1].stdin_ref(), Some(CommandInput::Bytes(bytes)) if bytes == &read_tunnel_credentials(&source).unwrap()));
    assert!(calls[2].display().contains("'edge' 'install' 'cloudflare' '--credentials'"));
    assert!(calls[2].display().contains("sudo -n"));
    assert!(calls[3].display().contains("rm -f"));
    assert!(calls.iter().all(|call| !call.display().contains(SECRET)));
    assert!(calls[2].stdin_ref().is_none());
}

#[cfg(unix)]
#[test]
fn credential_reader_rejects_symlinks_and_oversized_files() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("credentials.json");
    fs::write(&source, credential()).unwrap();
    let link = root.path().join("link.json");
    std::os::unix::fs::symlink(&source, &link).unwrap();
    assert!(read_tunnel_credentials(&link).is_err());
    fs::write(&source, vec![b'x'; 17 * 1024]).unwrap();
    assert!(read_tunnel_credentials(&source).is_err());
}
