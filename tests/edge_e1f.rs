//! Bootstrap help, provider diagnostics, guarded removal and owned purge.
use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::edge::{CLOUDFLARE_SERVICE, EdgeManager, EdgeModuleInstaller, RawEdgeRoute, TlsMode, install_cloudflare, uninstall_provider};
use ripuh::privilege::PrivilegedOperations;
use ripuh::uninstall::{UninstallOptions, Uninstaller};
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::{fs, path::PathBuf, process::Command};

const SECRET: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
fn credential() -> Vec<u8> {
    format!(r#"{{"AccountTag":"0123456789abcdef0123456789abcdef","TunnelID":"bc73ee8a-5f70-4ac7-9466-51201a93a915","TunnelSecret":"{SECRET}"}}"#).into_bytes()
}
fn install(paths: &RipuhPaths) {
    let runner = RecordingCommandRunner::with_outputs([2, 2, 1].map(|code| CommandOutput::failure(code, Vec::new())));
    install_cloudflare(&runner, paths, &credential()).unwrap();
}

#[test]
fn bootstrap_help_and_conflicts_are_offline() {
    for (exe, prefix) in [(env!("CARGO_BIN_EXE_ripuh"), vec!["install"]), (env!("CARGO_BIN_EXE_ripuhdev"), vec!["util", "bootstrap"])] {
        let help = Command::new(exe).args(&prefix).arg("--help").output().unwrap();
        assert!(help.status.success());
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(text.contains("--cloudflare-credentials") && text.contains("cert.pem"));
        let conflict = Command::new(exe).args(&prefix).args(["--edge", "--cloudflare-credentials", "example.json"]).output().unwrap();
        assert!(!conflict.status.success());
        assert!(String::from_utf8_lossy(&conflict.stderr).contains("cannot be used with"));
    }
}

#[cfg(unix)]
#[test]
fn doctor_detects_cloudflare_drift_and_exposed_credential_without_echoing_secret() {
    use ripuh::doctor::{CheckLevel, run_doctor};
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    install(&paths);
    let runner = RecordingCommandRunner::default();
    let report = run_doctor(&runner, &paths).unwrap();
    assert!(report.checks.iter().any(|c| c.level == CheckLevel::Ok && c.message.contains("Cloudflare unit, ingress and private credential match")));
    let dir = paths.edge_dir.join("cloudflare");
    let config = dir.join("config.yml");
    let before = fs::read(&config).unwrap();
    fs::write(&config, [before.as_slice(), b"# drift\n"].concat()).unwrap();
    let report = run_doctor(&runner, &paths).unwrap();
    assert!(report.checks.iter().any(|c| c.level == CheckLevel::Error && c.message.contains("ingress differs")));
    fs::write(&config, before).unwrap();
    fs::set_permissions(dir.join("credentials.json"), fs::Permissions::from_mode(0o644)).unwrap();
    let report = run_doctor(&runner, &paths).unwrap();
    assert!(report.checks.iter().any(|c| c.level == CheckLevel::Error && c.message.contains("unsafe Cloudflare file ownership or mode")));
    assert!(report.checks.iter().all(|c| !c.message.contains(SECRET)));
}

#[test]
fn application_removal_refuses_active_and_dormant_routes() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    let runner = RecordingCommandRunner::default();
    let name = AppName::parse("example-api").unwrap();
    let registry = AppRegistry::new(paths.clone());
    registry.register(RawAppConfig { schema: 1, name: name.to_string(), description: String::new(),
        install_root: paths.apps_root.join(name.as_str()), entrypoint: PathBuf::from("api"),
        service_user: name.service_user_name(), environment_file: paths.env_dir.join("example-api.env"),
        keep_releases: 5, health: None }).unwrap();
    EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().unwrap();
    let manager = EdgeManager::new(&runner, paths.clone());
    let route = manager.put(RawEdgeRoute { schema: 1, host: "api.example.com".into(), app: name.to_string(), upstream: "http://127.0.0.1:8080".into(), tls: TlsMode::None }, false).unwrap();
    let operations = PrivilegedOperations::new(&runner, paths.clone());
    let count = runner.calls().len();
    assert!(operations.remove_app(&name).unwrap_err().to_string().contains("api.example.com"));
    assert_eq!(runner.calls().len(), count);
    uninstall_provider(&runner, &paths, None).unwrap();
    let count = runner.calls().len();
    assert!(operations.remove_app(&name).is_err());
    assert_eq!(runner.calls().len(), count);
    manager.remove(&route.host).unwrap();
    operations.remove_app(&name).unwrap();
    assert!(registry.load(&name).is_err());
}

#[test]
fn cloudflare_purge_refuses_foreign_unit_then_removes_only_owned_integration() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    install(&paths);
    let unit = paths.systemd_unit_dir.join(CLOUDFLARE_SERVICE);
    let owned = fs::read(&unit).unwrap();
    fs::write(&unit, b"foreign replacement").unwrap();
    let unrelated = paths.systemd_unit_dir.join("cloudflared.service");
    fs::write(&unrelated, b"external connector").unwrap();
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"0\n".to_vec())]);
    let uninstaller = Uninstaller::new(&runner, paths.clone());
    assert!(uninstaller.uninstall(UninstallOptions { purge: true }).is_err());
    assert!(paths.edge_dir.join("cloudflare/credentials.json").exists());
    assert_eq!(fs::read(&unit).unwrap(), b"foreign replacement");
    fs::write(&unit, owned).unwrap();
    runner.push_output(CommandOutput::success(b"0\n".to_vec()));
    uninstaller.uninstall(UninstallOptions { purge: true }).unwrap();
    assert!(!paths.config_root.exists());
    assert!(!unit.exists());
    assert_eq!(fs::read(&unrelated).unwrap(), b"external connector");
    assert!(runner.calls().iter().all(|c| c.program() != "apt-get" && !c.display().contains("disable --now cloudflared.service")));
}
