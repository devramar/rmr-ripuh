//! Provider selection must preserve legacy routes and refuse unsupported native operations.

use ripuh::config::RipuhPaths;
use ripuh::edge::{
    EdgeHost, EdgeManager, EdgeModuleInstaller, EdgeProviderKind, EdgeRoute,
    EdgeRouteRegistry, RawEdgeRoute, TlsMode, load_provider_selection,
};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use ripuh::util::lock::FileLock;
use std::fs;
use tempfile::tempdir;

fn select(paths: &RipuhPaths, value: &str) {
    fs::create_dir_all(&paths.edge_dir).unwrap();
    fs::write(paths.edge_dir.join("provider.toml"), value).unwrap();
}

fn legacy_nginx(paths: &RipuhPaths) {
    fs::create_dir_all(&paths.modules_dir).unwrap();
    fs::write(paths.module_marker("nginx"), "schema = 1\nname = \"nginx\"\n").unwrap();
}

fn route() -> RawEdgeRoute {
    RawEdgeRoute {
        schema: 1,
        host: "api.example.test".into(),
        app: "test-api".into(),
        upstream: "http://127.0.0.1:8080".into(),
        tls: TlsMode::None,
    }
}

#[test]
fn absent_provider_is_read_only_and_never_invokes_nginx() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    let manager = EdgeManager::new(&runner, paths.clone());
    let status = manager.status().unwrap();
    assert_eq!(status.provider, EdgeProviderKind::None);
    assert!(!status.nginx_installed && !status.nginx_active && !status.auto_tls_installed);
    assert!(!paths.edge_dir.join("provider.toml").exists());
    let host = EdgeHost::parse("api.example.test").unwrap();
    assert!(manager.put(route(), false).is_err());
    assert!(manager.remove(&host).is_err());
    assert!(manager.test().is_err());
    assert!(manager.reload().is_err());
    assert!(manager.apply().is_err());
    assert!(manager.issue(&host).is_err());
    assert!(manager.renew(true).is_err());
    assert!(runner.calls().is_empty());
    assert!(manager.list().unwrap().is_empty());
    assert!(!paths.nginx_config_file.exists());
}

#[test]
fn legacy_nginx_migration_preserves_routes_and_tls_bytes() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    legacy_nginx(&paths);
    let tls = b"schema = 1\nemail = \"dev@example.test\"\n";
    fs::write(paths.module_marker("auto-tls"), tls).unwrap();
    let mut raw = route();
    raw.tls = TlsMode::Auto;
    let route = EdgeRoute::validate(raw).unwrap();
    EdgeRouteRegistry::new(paths.clone()).save(&route).unwrap();
    let route_path = paths.edge_routes_dir.join("api.example.test.toml");
    let before = fs::read(&route_path).unwrap();
    fs::create_dir_all(paths.nginx_config_file.parent().unwrap()).unwrap();
    fs::write(&paths.nginx_config_file, b"unchanged generated config").unwrap();
    let runner = RecordingCommandRunner::default();
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Nginx);
    assert!(!paths.edge_dir.join("provider.toml").exists());
    let installer = EdgeModuleInstaller::new(&runner, paths.clone());
    assert_eq!(installer.migrate_selection().unwrap(), EdgeProviderKind::Nginx);
    let selection = fs::read(paths.edge_dir.join("provider.toml")).unwrap();
    assert_eq!(installer.migrate_selection().unwrap(), EdgeProviderKind::Nginx);
    assert_eq!(fs::read(paths.edge_dir.join("provider.toml")).unwrap(), selection);
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Nginx);
    assert_eq!(fs::read(route_path).unwrap(), before);
    assert_eq!(fs::read(paths.module_marker("auto-tls")).unwrap(), tls);
    assert_eq!(fs::read(&paths.nginx_config_file).unwrap(), b"unchanged generated config");
    assert!(runner.calls().is_empty());
}

#[test]
fn install_selects_nginx_and_can_repair_the_same_provider() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    let installer = EdgeModuleInstaller::new(&runner, paths.clone());
    assert_eq!(installer.migrate_selection().unwrap(), EdgeProviderKind::None);
    let manager = EdgeManager::new(&runner, paths.clone());
    installer.install_nginx().unwrap();
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Nginx);
    assert!(paths.module_marker("nginx").is_file());
    let status = manager.status().unwrap();
    assert_eq!(status.provider, EdgeProviderKind::Nginx);
    assert!(status.nginx_installed && status.nginx_active && !status.auto_tls_installed);
    assert!(manager.renew(true).is_err());
    installer.install_auto_tls("dev@example.test").unwrap();
    assert!(manager.status().unwrap().auto_tls_installed);
    installer.install_nginx().unwrap();
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Nginx);
}

#[test]
fn invalid_or_conflicting_selection_never_falls_back_or_installs() {
    for value in [
        "schema = 1\nprovider = \"none\"\n",
        "schema = 1\nprovider = \"cloudflare\"\n",
        "schema = 1\nprovider = \"caddy\"\n",
        "schema = 2\nprovider = \"nginx\"\n",
        "schema = 1\nprovider = \"unknown\"\n",
        "not toml",
    ] {
        let temp = tempdir().unwrap();
        let paths = RipuhPaths::isolated(temp.path());
        legacy_nginx(&paths);
        select(&paths, value);
        let runner = RecordingCommandRunner::default();
        let manager = EdgeManager::new(&runner, paths.clone());
        let installer = EdgeModuleInstaller::new(&runner, paths.clone());
        assert!(load_provider_selection(&paths).is_err());
        assert!(manager.status().is_err());
        assert!(manager.reload().is_err());
        assert!(manager.renew(true).is_err());
        assert!(installer.migrate_selection().is_err());
        assert!(installer.install_nginx().is_err());
        assert!(installer.install_auto_tls("dev@example.test").is_err());
        assert!(runner.calls().is_empty());
        assert_eq!(fs::read_to_string(paths.edge_dir.join("provider.toml")).unwrap(), value);
    }
}

#[test]
fn reserved_provider_names_and_windows_nginx_are_not_implemented() {
    for (platform, provider) in [
        (HostPlatform::Windows, "cloudflare"),
        (HostPlatform::Linux, "caddy"),
        (HostPlatform::Windows, "nginx"),
    ] {
        let temp = tempdir().unwrap();
        let paths = RipuhPaths::isolated_for(temp.path(), platform);
        select(&paths, &format!("schema = 1\nprovider = \"{provider}\"\n"));
        assert!(load_provider_selection(&paths).unwrap().require_supported(platform).is_err());
        let runner = RecordingCommandRunner::default();
        let manager = EdgeManager::new(&runner, paths.clone());
        assert!(manager.status().is_err());
        assert!(manager.test().is_err());
        assert!(manager.put(route(), false).is_err());
        assert!(EdgeModuleInstaller::new(&runner, paths).install_nginx().is_err());
        assert!(runner.calls().is_empty());
    }
}

#[test]
fn pending_install_and_orphaned_tls_do_not_imply_availability() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    select(&paths, "schema = 1\nprovider = \"nginx\"\n");
    let runner = RecordingCommandRunner::default();
    let manager = EdgeManager::new(&runner, paths.clone());
    let status = manager.status().unwrap();
    assert_eq!(status.provider, EdgeProviderKind::Nginx);
    assert!(!status.nginx_installed && !status.nginx_active);
    assert!(manager.apply().is_err());
    assert!(runner.calls().is_empty());
    fs::create_dir_all(&paths.modules_dir).unwrap();
    fs::write(paths.module_marker("auto-tls"), b"orphan").unwrap();
    assert!(load_provider_selection(&paths).is_err());
    assert!(EdgeModuleInstaller::new(&runner, paths).install_auto_tls("dev@example.test").is_err());
    assert!(runner.calls().is_empty());
}

#[test]
fn failed_install_does_not_publish_installed_marker_and_migration_respects_lock() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::failure(1, b"apt failed".to_vec())]);
    let installer = EdgeModuleInstaller::new(&runner, paths.clone());
    let lock = FileLock::acquire(paths.locks_dir.join("edge.lock")).unwrap();
    assert!(installer.migrate_selection().is_err());
    drop(lock);
    installer.migrate_selection().unwrap();
    assert!(installer.install_nginx().is_err());
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::None);
    assert!(!paths.module_marker("nginx").exists());
}

#[test]
fn unassigned_routes_require_review_before_enabling_a_provider() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    EdgeRouteRegistry::new(paths.clone()).save(&EdgeRoute::validate(route()).unwrap()).unwrap();
    let runner = RecordingCommandRunner::default();
    assert!(EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().is_err());
    assert!(runner.calls().is_empty());
    assert_eq!(EdgeRouteRegistry::new(paths).list().unwrap().len(), 1);
}

#[test]
fn retained_auto_tls_routes_cannot_be_activated_without_certificate_module() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    legacy_nginx(&paths);
    let mut raw = route();
    raw.tls = TlsMode::Auto;
    EdgeRouteRegistry::new(paths.clone()).save(&EdgeRoute::validate(raw).unwrap()).unwrap();
    let runner = RecordingCommandRunner::default();
    assert!(EdgeManager::new(&runner, paths.clone()).apply().is_err());
    assert!(EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().is_err());
    assert!(runner.calls().is_empty());
    assert_eq!(EdgeRouteRegistry::new(paths).list().unwrap().len(), 1);
}

#[test]
fn purge_refuses_unimplemented_provider_before_removing_state() {
    use ripuh::uninstall::{UninstallOptions, Uninstaller};
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    select(&paths, "schema = 1\nprovider = \"cloudflare\"\n");
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"0\n".to_vec())]);
    assert!(Uninstaller::new(&runner, paths.clone()).uninstall(UninstallOptions { purge: true }).is_err());
    assert!(paths.edge_dir.join("provider.toml").is_file());
    assert_eq!(runner.calls().len(), 1); // Root preflight only.
}
