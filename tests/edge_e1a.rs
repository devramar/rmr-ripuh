//! Shared manager transactions must work without a native Nginx dependency.

use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::edge::{
    EdgeHost, EdgeManager, EdgeModuleInstaller, EdgeProvider, EdgeProviderStatus, EdgeRoute,
    RawEdgeRoute, TlsMode,
};
use ripuh::error::{Result, RipuhError};
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use ripuh::util::lock::FileLock;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

fn register_app(paths: &RipuhPaths) {
    let name = AppName::parse("test-api").unwrap();
    AppRegistry::new(paths.clone())
        .register(RawAppConfig {
            schema: 1,
            name: name.to_string(),
            description: String::new(),
            install_root: paths.apps_root.join("test-api"),
            entrypoint: PathBuf::from("api"),
            service_user: name.service_user_name(),
            environment_file: paths.env_dir.join("test-api.env"),
            keep_releases: 5,
            health: None,
        })
        .unwrap();
}

fn route(port: u16) -> RawEdgeRoute {
    RawEdgeRoute {
        schema: 1,
        host: "api.example.test".to_owned(),
        app: "test-api".to_owned(),
        upstream: format!("http://127.0.0.1:{port}"),
        tls: TlsMode::None,
    }
}

struct FakeProvider<'a> {
    applied: &'a RefCell<Vec<Vec<EdgeRoute>>>,
    fail_next: &'a Cell<u32>,
}

fn unsupported_tls() -> Result<()> {
    Err(RipuhError::Message("provider has no local certificate management".into()))
}

impl EdgeProvider for FakeProvider<'_> {
    fn status(&self) -> Result<EdgeProviderStatus> {
        Ok(EdgeProviderStatus { installed: true, active: true, local_tls_installed: false })
    }
    fn require_available(&self) -> Result<()> { Ok(()) }
    fn validate_route(&self, route: &EdgeRoute) -> Result<()> {
        if route.tls == TlsMode::Auto { unsupported_tls() } else { Ok(()) }
    }
    fn apply(&self, routes: &[EdgeRoute]) -> Result<()> {
        self.applied.borrow_mut().push(routes.to_vec());
        if self.fail_next.get() > 0 {
            self.fail_next.set(self.fail_next.get() - 1);
            return Err(RipuhError::Message("activation failed".into()));
        }
        Ok(())
    }
    fn test(&self) -> Result<()> { Ok(()) }
    fn reload(&self) -> Result<()> { Ok(()) }
    fn require_certificate_management(&self) -> Result<()> { unsupported_tls() }
    fn needs_certificate(&self, _route: &EdgeRoute) -> bool { false }
    fn issue_certificate(&self, _route: &EdgeRoute) -> Result<()> { unsupported_tls() }
    fn renew_certificates(&self, _dry_run: bool) -> Result<()> { unsupported_tls() }
}

#[test]
fn shared_manager_validates_and_rolls_back_without_nginx() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    register_app(&paths);
    let applied = RefCell::new(Vec::new());
    let fail_next = Cell::new(0);
    let manager = EdgeManager::with_provider(FakeProvider { applied: &applied, fail_next: &fail_next }, paths.clone());
    let mut bad = route(8080);
    bad.upstream = "http://192.0.2.1:8080".into();
    assert!(manager.put(bad, false).is_err());
    let mut bad = route(8080);
    bad.app = "missing-api".into();
    assert!(manager.put(bad, false).is_err());
    let mut bad = route(8080);
    bad.tls = TlsMode::Auto;
    assert!(manager.put(bad, false).is_err());
    assert!(applied.borrow().is_empty());
    assert!(manager.list().unwrap().is_empty());

    let first = manager.put(route(8080), false).unwrap();
    assert!(manager.put(route(8081), false).is_err());
    fail_next.set(1);
    assert!(manager.put(route(8081), true).is_err());
    assert_eq!(manager.show(&first.host).unwrap(), first);
    assert_eq!(applied.borrow().len(), 3);
    assert_eq!(applied.borrow().last().unwrap(), &vec![first.clone()]);

    fail_next.set(1);
    assert!(manager.remove(&first.host).is_err());
    assert_eq!(manager.show(&first.host).unwrap(), first);
    assert_eq!(applied.borrow().len(), 5);
    let before = applied.borrow().len();
    assert!(manager.issue(&first.host).is_err());
    assert!(manager.renew(false).is_err());
    assert_eq!(applied.borrow().len(), before);
    assert_eq!(manager.provider_status().unwrap().1, 1);
    manager.remove(&first.host).unwrap();
    assert!(manager.list().unwrap().is_empty());
    assert!(applied.borrow().last().unwrap().is_empty());
    assert!(!paths.nginx_config_file.exists());
}

#[test]
fn edge_lock_rejects_concurrent_mutation_and_install_before_native_commands() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    let manager = EdgeManager::new(&runner, paths.clone());
    let lock = FileLock::acquire(paths.locks_dir.join("edge.lock")).unwrap();
    assert!(manager.put(route(8080), false).is_err());
    assert!(manager.reload().is_err());
    assert!(EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().is_err());
    assert!(runner.calls().is_empty());
    assert!(manager.list().unwrap().is_empty());
    drop(lock);
    EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().unwrap();
    assert!(paths.module_marker("nginx").is_file());
}

#[test]
fn nginx_reload_failure_restores_previous_bytes_and_registry() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    EdgeModuleInstaller::new(&runner, paths.clone()).install_nginx().unwrap();
    register_app(&paths);
    let manager = EdgeManager::new(&runner, paths.clone());
    let old = manager.put(route(8080), false).unwrap();
    let previous_bytes = fs::read(&paths.nginx_config_file).unwrap();
    let before = runner.calls().len();
    runner.push_output(CommandOutput::success(Vec::new()));
    runner.push_output(CommandOutput::failure(1, b"reload failed".to_vec()));
    assert!(manager.put(route(8081), true).is_err());
    assert_eq!(manager.show(&old.host).unwrap(), old);
    assert_eq!(fs::read(&paths.nginx_config_file).unwrap(), previous_bytes);
    let calls = runner.calls();
    let commands: Vec<_> = calls[before..].iter().map(|call| call.display()).collect();
    assert_eq!(commands, ["nginx -t", "systemctl reload nginx", "nginx -t", "systemctl reload nginx", "nginx -t", "systemctl reload nginx"]);
}

#[test]
fn nginx_missing_certificate_rolls_back_and_dry_run_does_not_reload() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    EdgeModuleInstaller::new(&runner, paths.clone()).install_auto_tls("dev@example.test").unwrap();
    register_app(&paths);
    let manager = EdgeManager::new(&runner, paths.clone());
    let mut raw = route(8080);
    raw.tls = TlsMode::Auto;
    let before = runner.calls().len();
    // A successful command without certificate files must not commit the route.
    assert!(manager.put(raw, false).is_err());
    let host = EdgeHost::parse("api.example.test").unwrap();
    assert!(manager.show(&host).is_err());
    let calls = runner.calls();
    let commands: Vec<_> = calls[before..].iter().map(|call| call.display()).collect();
    assert_eq!(commands.len(), 5);
    assert_eq!(&commands[..2], ["nginx -t", "systemctl reload nginx"]);
    assert!(commands[2].starts_with("certbot certonly --webroot"));
    assert_eq!(&commands[3..], ["nginx -t", "systemctl reload nginx"]);
    let before = runner.calls().len();
    manager.renew(true).unwrap();
    assert_eq!(runner.calls().len(), before + 1);
    assert_eq!(runner.calls().last().unwrap().display(), "certbot renew --dry-run");
}

#[test]
fn shared_manager_reports_double_failure_during_route_recovery() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    register_app(&paths);
    let applied = RefCell::new(Vec::new());
    let fail_next = Cell::new(0);
    let manager = EdgeManager::with_provider(FakeProvider { applied: &applied, fail_next: &fail_next }, paths);
    let old = manager.put(route(8080), false).unwrap();
    fail_next.set(2);
    let error = manager.put(route(8081), true).unwrap_err().to_string();
    assert!(error.contains("provider restoration failed"));
    assert_eq!(manager.show(&old.host).unwrap(), old);
    fail_next.set(2);
    let error = manager.remove(&old.host).unwrap_err().to_string();
    assert!(error.contains("provider restoration failed"));
    assert_eq!(manager.show(&old.host).unwrap(), old);
}
