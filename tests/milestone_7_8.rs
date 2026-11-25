use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::edge::{
    EdgeHost, EdgeManager, EdgeModuleInstaller, EdgeRouteRegistry, RawEdgeRoute, TlsMode, nginx,
};
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

fn raw_app(paths: &RipuhPaths) -> RawAppConfig {
    let name = AppName::parse("test-api").unwrap();
    RawAppConfig {
        schema: 1,
        name: name.to_string(),
        description: String::new(),
        install_root: paths.apps_root.join("test-api"),
        entrypoint: PathBuf::from("api"),
        service_user: name.service_user_name(),
        environment_file: paths.env_dir.join("test-api.env"),
        keep_releases: 5,
        health: None,
    }
}

#[test]
fn nginx_module_and_route_render_transactionally() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    EdgeModuleInstaller::new(&runner, paths.clone())
        .install_nginx()
        .unwrap();
    AppRegistry::new(paths.clone())
        .register(raw_app(&paths))
        .unwrap();

    let route = EdgeManager::new(&runner, paths.clone())
        .put(
            RawEdgeRoute {
                schema: 1,
                host: "api.example.test".to_owned(),
                app: "test-api".to_owned(),
                upstream: "http://127.0.0.1:7248".to_owned(),
                tls: TlsMode::None,
            },
            false,
        )
        .unwrap();
    assert_eq!(route.host.as_str(), "api.example.test");
    let rendered = fs::read_to_string(&paths.nginx_config_file).unwrap();
    assert!(rendered.contains("server_name api.example.test;"));
    assert!(rendered.contains("proxy_pass http://127.0.0.1:7248;"));
    assert!(rendered.contains("/.well-known/acme-challenge/"));
}

#[test]
fn failed_nginx_validation_restores_route_registry() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    fs::create_dir_all(&paths.modules_dir).unwrap();
    fs::write(
        paths.module_marker("nginx"),
        "schema = 1\nname = \"nginx\"\n",
    )
    .unwrap();
    AppRegistry::new(paths.clone())
        .register(raw_app(&paths))
        .unwrap();
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::failure(1, b"nginx syntax error".to_vec()),
        CommandOutput::success(Vec::new()),
        CommandOutput::success(Vec::new()),
    ]);
    let result = EdgeManager::new(&runner, paths.clone()).put(
        RawEdgeRoute {
            schema: 1,
            host: "bad.example.test".to_owned(),
            app: "test-api".to_owned(),
            upstream: "http://127.0.0.1:7248".to_owned(),
            tls: TlsMode::None,
        },
        false,
    );
    assert!(result.is_err());
    assert!(
        EdgeRouteRegistry::new(paths)
            .load(&EdgeHost::parse("bad.example.test").unwrap())
            .is_err()
    );
}

#[test]
fn auto_tls_render_uses_certbot_stable_paths() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let route = ripuh::edge::EdgeRoute::validate(RawEdgeRoute {
        schema: 1,
        host: "api.example.test".to_owned(),
        app: "test-api".to_owned(),
        upstream: "http://127.0.0.1:7248".to_owned(),
        tls: TlsMode::Auto,
    })
    .unwrap();
    let base = paths.certbot_root.join("live/api.example.test");
    fs::create_dir_all(&base).unwrap();
    fs::write(base.join("fullchain.pem"), b"cert").unwrap();
    fs::write(base.join("privkey.pem"), b"key").unwrap();
    let config = nginx::render(&paths, &[route]);
    assert!(config.contains("listen 443 ssl;"));
    assert!(config.contains(base.join("fullchain.pem").to_string_lossy().as_ref()));
    assert!(config.contains("return 301 https://$host$request_uri;"));
}

#[test]
fn auto_tls_install_creates_owned_renewal_units() {
    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();
    let modules = EdgeModuleInstaller::new(&runner, paths.clone());
    modules.install_auto_tls("dev@example.test").unwrap();
    assert!(paths.module_marker("nginx").is_file());
    assert!(paths.module_marker("auto-tls").is_file());
    assert!(paths.certbot_deploy_hook.is_file());
    assert!(
        paths
            .systemd_unit_dir
            .join("ripuh-certbot-renew.timer")
            .is_file()
    );
    assert!(
        paths
            .systemd_unit_dir
            .join("ripuh-certbot-renew.service")
            .is_file()
    );
}

#[test]
fn edge_upstream_cannot_escape_loopback() {
    let bad = RawEdgeRoute {
        schema: 1,
        host: "api.example.test".to_owned(),
        app: "test-api".to_owned(),
        upstream: "http://10.0.0.4:7248".to_owned(),
        tls: TlsMode::None,
    };
    assert!(ripuh::edge::EdgeRoute::validate(bad).is_err());
}

#[test]
fn plain_uninstall_preserves_managed_data_for_replacement() {
    use ripuh::uninstall::{UninstallOptions, Uninstaller};

    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    fs::create_dir_all(&paths.apps_dir).unwrap();
    fs::create_dir_all(&paths.state_root).unwrap();
    fs::create_dir_all(&paths.systemd_unit_dir).unwrap();
    fs::create_dir_all(paths.sudoers_file.parent().unwrap()).unwrap();
    fs::create_dir_all(paths.sshd_dropin_file.parent().unwrap()).unwrap();
    fs::create_dir_all(paths.operator_binary.parent().unwrap()).unwrap();
    fs::create_dir_all(paths.privileged_binary.parent().unwrap()).unwrap();
    fs::write(paths.apps_dir.join("kept.toml"), b"preserve me").unwrap();
    fs::write(paths.operator_binary.clone(), b"ripuh").unwrap();
    fs::write(paths.privileged_binary.clone(), b"ripuh-priv").unwrap();
    fs::write(paths.launcher_binary(), b"ripuh-host").unwrap();
    fs::write(paths.sudoers_file.clone(), b"sudoers").unwrap();
    fs::write(paths.sshd_dropin_file.clone(), b"sshd").unwrap();
    fs::write(paths.systemd_unit_dir.join("ripuh-updater.path"), b"unit").unwrap();
    fs::write(
        paths.systemd_unit_dir.join("ripuh-updater.service"),
        b"unit",
    )
    .unwrap();

    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"0\n".to_vec())]);
    Uninstaller::new(&runner, paths.clone())
        .uninstall(UninstallOptions { purge: false })
        .unwrap();

    assert!(paths.apps_dir.join("kept.toml").is_file());
    assert!(paths.config_root.is_dir());
    assert!(
        paths.sshd_dropin_file.is_file(),
        "replacement uninstall must keep deploy SSH restrictions active"
    );
    assert!(!paths.operator_binary.exists());
    assert!(!paths.privileged_binary.exists());
    assert!(paths.launcher_binary().is_file());
}

#[test]
fn purge_removes_ripuh_edge_state_but_not_certbot_ca_storage_or_packages() {
    use ripuh::uninstall::{UninstallOptions, Uninstaller};

    let temp = tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    for directory in [
        &paths.modules_dir,
        &paths.systemd_unit_dir,
        paths.certbot_deploy_hook.parent().unwrap(),
        paths.nginx_config_file.parent().unwrap(),
        &paths.certbot_root,
    ] {
        fs::create_dir_all(directory).unwrap();
    }
    fs::write(
        paths.module_marker("nginx"),
        "schema = 1\nname = \"nginx\"\n",
    )
    .unwrap();
    fs::write(
        paths.module_marker("auto-tls"),
        "schema = 1\nemail = \"dev@example.test\"\n",
    )
    .unwrap();
    fs::write(paths.nginx_config_file.clone(), b"nginx").unwrap();
    fs::write(paths.certbot_deploy_hook.clone(), b"hook").unwrap();
    fs::write(
        paths.systemd_unit_dir.join("ripuh-certbot-renew.service"),
        b"unit",
    )
    .unwrap();
    fs::write(
        paths.systemd_unit_dir.join("ripuh-certbot-renew.timer"),
        b"unit",
    )
    .unwrap();
    fs::write(paths.certbot_root.join("account-state"), b"certbot-owned").unwrap();

    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"0\n".to_vec())]);
    Uninstaller::new(&runner, paths.clone())
        .uninstall(UninstallOptions { purge: true })
        .unwrap();

    assert!(!paths.config_root.exists());
    assert!(!paths.nginx_config_file.exists());
    assert!(paths.certbot_root.join("account-state").is_file());
    assert!(
        runner
            .calls()
            .iter()
            .all(|call| call.program().to_string_lossy() != "apt-get")
    );
}
