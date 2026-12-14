//! Provider unplug and cross-provider reattachment preserve desired routes.
use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::edge::{EdgeManager, EdgeModuleInstaller, EdgeProviderKind, EdgeRouteRegistry, RawEdgeRoute, TlsMode, CLOUDFLARE_SERVICE, install_cloudflare, load_provider_selection, uninstall_provider};
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::{fs, path::PathBuf};

const ID: &str = "bc73ee8a-5f70-4ac7-9466-51201a93a915";
fn credential() -> Vec<u8> {
    format!(r#"{{"AccountTag":"0123456789abcdef0123456789abcdef","TunnelSecret":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","TunnelID":"{ID}"}}"#).into_bytes()
}
fn cloudflare_preflight(runner: &RecordingCommandRunner) {
    for code in [2, 2, 1] { runner.push_output(CommandOutput::failure(code, Vec::new())); }
}
fn register(paths: &RipuhPaths) {
    let name = AppName::parse("test-api").unwrap();
    AppRegistry::new(paths.clone()).register(RawAppConfig {
        schema: 1, name: name.to_string(), description: String::new(),
        install_root: paths.apps_root.join("test-api"), entrypoint: PathBuf::from("api"),
        service_user: name.service_user_name(), environment_file: paths.env_dir.join("test-api.env"),
        keep_releases: 5, health: None,
    }).unwrap();
}
fn raw(port: u16) -> RawEdgeRoute {
    RawEdgeRoute { schema: 1, host: "api.example.test".into(), app: "test-api".into(), upstream: format!("http://127.0.0.1:{port}"), tls: TlsMode::None }
}

#[test]
fn nginx_to_cloudflare_to_nginx_reuses_routes_without_touching_packages() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    register(&paths);
    let runner = RecordingCommandRunner::default();
    let installer = EdgeModuleInstaller::new(&runner, paths.clone());
    installer.install_nginx().unwrap();
    let manager = EdgeManager::new(&runner, paths.clone());
    let route = manager.put(raw(8080), false).unwrap();
    let file = paths.edge_routes_dir.join("api.example.test.toml");
    let before = fs::read(&file).unwrap();
    let calls = runner.calls().len();
    assert!(uninstall_provider(&runner, &paths, Some(EdgeProviderKind::Cloudflare)).is_err());
    assert_eq!(runner.calls().len(), calls);
    uninstall_provider(&runner, &paths, Some(EdgeProviderKind::Nginx)).unwrap();
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::None);
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(!paths.nginx_config_file.exists());
    assert!(!paths.module_marker("nginx").exists());
    assert!(runner.calls()[calls..].iter().all(|spec| spec.program() != "apt-get" && !spec.display().contains("disable --now nginx")));
    assert_eq!(manager.show(&route.host).unwrap(), route);
    cloudflare_preflight(&runner);
    install_cloudflare(&runner, &paths, &credential()).unwrap();
    let config = paths.edge_dir.join("cloudflare/config.yml");
    assert!(fs::read_to_string(&config).unwrap().contains("hostname: 'api.example.test'\n    service: 'http://127.0.0.1:8080'"));
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Cloudflare);
    manager.put(raw(8081), true).unwrap();
    assert!(fs::read_to_string(&config).unwrap().contains("http://127.0.0.1:8081"));
    let before = fs::read(&file).unwrap();
    uninstall_provider(&runner, &paths, None).unwrap();
    assert!(!paths.edge_dir.join("cloudflare").exists());
    assert!(!paths.systemd_unit_dir.join(CLOUDFLARE_SERVICE).exists());
    assert!(!paths.module_marker("cloudflare").exists());
    assert_eq!(fs::read(&file).unwrap(), before);
    installer.install_nginx().unwrap();
    assert!(fs::read_to_string(&paths.nginx_config_file).unwrap().contains("proxy_pass http://127.0.0.1:8081;"));
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(!paths.edge_dir.join("detached-routes").exists());
}

#[test]
fn detached_routes_are_editable_without_native_calls_and_missing_apps_block_reattachment() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    register(&paths);
    let runner = RecordingCommandRunner::default();
    let installer = EdgeModuleInstaller::new(&runner, paths.clone());
    installer.install_nginx().unwrap();
    let manager = EdgeManager::new(&runner, paths.clone());
    let route = manager.put(raw(8080), false).unwrap();
    uninstall_provider(&runner, &paths, None).unwrap();
    let calls = runner.calls().len();
    manager.put(raw(8082), true).unwrap();
    fs::remove_file(paths.apps_dir.join("test-api.toml")).unwrap();
    assert!(installer.install_nginx().is_err());
    assert!(install_cloudflare(&runner, &paths, &credential()).is_err());
    assert_eq!(runner.calls().len(), calls);
    manager.remove(&route.host).unwrap();
    assert!(manager.list().unwrap().is_empty());
    assert_eq!(runner.calls().len(), calls);
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::None);
}

#[test]
fn failed_nginx_unplug_restores_configuration_and_refuses_foreign_files() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    let runner = RecordingCommandRunner::default();
    EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().unwrap();
    let original = fs::read(&paths.nginx_config_file).unwrap();
    runner.push_output(CommandOutput::success(Vec::new())); // nginx -t
    runner.push_output(CommandOutput::success(Vec::new())); // is-active
    runner.push_output(CommandOutput::failure(1, Vec::new())); // reload
    assert!(uninstall_provider(&runner, &paths, None).is_err());
    assert_eq!(fs::read(&paths.nginx_config_file).unwrap(), original);
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::Nginx);
    assert!(!paths.edge_dir.join("detached-routes").exists());
    fs::write(&paths.nginx_config_file, b"foreign configuration").unwrap();
    let calls = runner.calls().len();
    assert!(uninstall_provider(&runner, &paths, None).is_err());
    assert_eq!(runner.calls().len(), calls);
    assert_eq!(fs::read(&paths.nginx_config_file).unwrap(), b"foreign configuration");
}

#[test]
fn cloudflare_failed_restart_restores_route_and_generated_configuration() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    register(&paths);
    let runner = RecordingCommandRunner::default();
    cloudflare_preflight(&runner);
    install_cloudflare(&runner, &paths, &credential()).unwrap();
    let manager = EdgeManager::new(&runner, paths.clone());
    let route = manager.put(raw(8080), false).unwrap();
    let path = paths.edge_dir.join("cloudflare/config.yml");
    let previous = fs::read(&path).unwrap();
    runner.push_output(CommandOutput::success(Vec::new())); // validate candidate
    runner.push_output(CommandOutput::failure(1, Vec::new())); // restart
    assert!(manager.put(raw(8081), true).is_err());
    assert_eq!(manager.show(&route.host).unwrap(), route);
    assert_eq!(fs::read(path).unwrap(), previous);
    assert!(runner.calls().iter().filter(|spec| spec.display().contains("restart ripuh-cloudflared.service")).count() >= 3);
}

#[test]
fn retained_tls_routes_require_local_certificates_and_restore_certbot_when_available() {
    let root = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(root.path());
    register(&paths);
    let runner = RecordingCommandRunner::default();
    cloudflare_preflight(&runner);
    install_cloudflare(&runner, &paths, &credential()).unwrap();
    let manager = EdgeManager::new(&runner, paths.clone());
    let mut route = raw(8080);
    route.tls = TlsMode::Auto;
    let route = manager.put(route, false).unwrap();
    uninstall_provider(&runner, &paths, None).unwrap();
    let installer = EdgeModuleInstaller::new(&runner, paths.clone());
    let calls = runner.calls().len();
    assert!(installer.install_auto_tls("dev@example.test").is_err());
    assert_eq!(runner.calls().len(), calls);
    assert_eq!(load_provider_selection(&paths).unwrap(), EdgeProviderKind::None);
    let (cert, key) = ripuh::edge::nginx::certificate_paths(&paths, &route);
    fs::create_dir_all(cert.parent().unwrap()).unwrap();
    fs::write(&cert, b"synthetic certificate").unwrap();
    fs::write(&key, b"synthetic key").unwrap();
    assert!(installer.install_nginx().is_err());
    installer.install_auto_tls("dev@example.test").unwrap();
    assert!(fs::read_to_string(&paths.nginx_config_file).unwrap().contains("listen 443 ssl;"));
    assert!(paths.module_marker("auto-tls").exists());
    uninstall_provider(&runner, &paths, None).unwrap();
    assert!(cert.exists() && key.exists());
    assert!(!paths.certbot_deploy_hook.exists());
    assert!(!paths.module_marker("auto-tls").exists());
    assert_eq!(EdgeRouteRegistry::new(paths).list().unwrap(), vec![route]);
}
