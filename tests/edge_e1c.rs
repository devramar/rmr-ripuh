//! Edge administration uses the same native CLI and existing administrator transport.

use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, AdminRequest, DevPaths, EdgeRequest, HostProfile, HostProfileName, HostRegistry, RipuhDev};
use ripuh::edge::{EdgeHost, EdgeRoute, RawEdgeRoute, TlsMode};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::path::Path;
use std::process::Command;

fn setup(root: &Path, platform: HostPlatform) -> (DevPaths, HostProfileName) {
    let paths = DevPaths::isolated(root.join("ripuh"));
    let host = HostProfileName::parse("test-host").unwrap();
    let mut profile = HostProfile::new(&host, "192.0.2.10".to_owned(), 2222, &DeployIdentityName::parse("dev-pc").unwrap()).unwrap();
    profile.platform = Some(platform);
    HostRegistry::new(paths.clone()).save(&profile).unwrap();
    (paths, host)
}

fn access() -> AdminAccess {
    AdminAccess { user: Some("admin".to_owned()), ..Default::default() }
}

fn route() -> EdgeRoute {
    EdgeRoute::validate(RawEdgeRoute {
        schema: 1, host: "API.example.test".into(), app: "my-api".into(),
        upstream: "http://localhost:8080".into(), tls: TlsMode::Auto,
    }).unwrap()
}

#[test]
fn every_edge_operation_maps_to_native_cli_and_correct_elevation() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), HostPlatform::Linux);
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    let route = route();
    let hostname = route.host.clone();
    let cases = [
        (EdgeRequest::Status, "'status'", false),
        (EdgeRequest::RouteList, "'route' 'list'", false),
        (EdgeRequest::RouteShow { host: hostname.clone() }, "'route' 'show' 'api.example.test'", false),
        (EdgeRequest::RoutePut { route: route.clone(), replace: false }, "'route' 'add' 'api.example.test' '--app' 'my-api' '--upstream' 'http://127.0.0.1:8080' '--tls' 'auto'", true),
        (EdgeRequest::RoutePut { route, replace: true }, "'route' 'edit' 'api.example.test' '--app' 'my-api' '--upstream' 'http://127.0.0.1:8080' '--tls' 'auto'", true),
        (EdgeRequest::RouteRemove { host: hostname.clone() }, "'route' 'remove' 'api.example.test'", true),
        (EdgeRequest::Test, "'test'", true),
        (EdgeRequest::Reload, "'reload'", true),
        (EdgeRequest::Uninstall { provider: Some(ripuh::edge::EdgeProviderKind::Nginx) }, "'uninstall' 'nginx'", true),
        (EdgeRequest::TlsIssue { host: hostname }, "'tls' 'issue' 'api.example.test'", true),
        (EdgeRequest::TlsRenew { dry_run: false }, "'tls' 'renew'", true),
        (EdgeRequest::TlsRenew { dry_run: true }, "'tls' 'renew' '--dry-run'", true),
        (EdgeRequest::InstallNginx { tls_email: None }, "'install' 'nginx'", true),
        (EdgeRequest::InstallNginx { tls_email: Some("ops+tls@example.test".into()) }, "'install' 'nginx' '--tls-email=ops+tls@example.test'", true),
    ];
    for (operation, tail, elevated) in &cases {
        dev.administer(&host, &access(), &AdminRequest::Edge(operation.clone()), true).unwrap();
        let calls = runner.calls();
        let spec = calls.last().unwrap();
        assert_eq!(spec.program(), "ssh");
        assert!(spec.args_ref().iter().any(|a| a == "admin@192.0.2.10"));
        assert!(spec.args_ref().iter().any(|a| a == "2222"));
        assert!(spec.args_ref().iter().any(|a| a == "ClearAllForwardings=yes"));
        assert!(spec.args_ref().iter().any(|a| a == "StrictHostKeyChecking=ask"));
        let prefix = if *elevated { "sudo -v || exit 77; exec sudo -- /usr/local/bin/ripuh" } else { "exec /usr/local/bin/ripuh" };
        assert_eq!(spec.args_ref().last().unwrap().to_string_lossy(), format!("{prefix} 'edge' {tail}"));
        assert_eq!(spec.args_ref().iter().any(|a| a == "-tt"), *elevated);
        assert!(spec.stdin_ref().is_none());
    }
    assert_eq!(runner.calls().len(), cases.len());
}

#[test]
fn reads_can_be_captured_but_mutations_require_streaming_and_noninteractive_sudo() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), HostPlatform::Linux);
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"route data\n".to_vec()),
        CommandOutput::failure(77, Vec::new()),
    ]);
    let dev = RipuhDev::new(&runner, paths);
    let reload = AdminRequest::Edge(EdgeRequest::Reload);
    assert!(dev.capture_administration(&host, &access(), &reload).is_err());
    assert!(runner.calls().is_empty());
    let output = dev.capture_administration(&host, &access(), &AdminRequest::Edge(EdgeRequest::RouteList)).unwrap();
    assert_eq!(output.stdout.as_slice(), b"route data\n");
    let error = dev.administer(&host, &access(), &reload, false).unwrap_err();
    assert!(matches!(error, ripuh::RipuhError::RemoteAdministration { code: 77, .. }));
    let calls = runner.calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[1].args_ref().iter().any(|arg| arg == "-T"));
    assert!(calls[1].args_ref().last().unwrap().to_string_lossy().starts_with("sudo -n -v || exit 77; exec sudo -n --"));
}

#[test]
fn invalid_requests_and_unsupported_windows_are_rejected_before_ssh() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = setup(root.path(), HostPlatform::Linux);
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    let mut invalid = route();
    invalid.upstream = "http://127.0.0.1:80; touch /tmp/never".into();
    assert!(dev.administer(&host, &access(), &AdminRequest::Edge(EdgeRequest::RoutePut { route: invalid, replace: false }), true).is_err());
    assert!(dev.administer(&host, &access(), &AdminRequest::Edge(EdgeRequest::InstallNginx { tls_email: Some("not an email".into()) }), true).is_err());
    assert!(dev.administer(&host, &AdminAccess { user: Some("deploy".into()), ..Default::default() }, &AdminRequest::Edge(EdgeRequest::Status), false).is_err());
    assert!(EdgeHost::parse("bad;host.test").is_err());
    let (paths, host) = setup(root.path(), HostPlatform::Windows);
    let dev = RipuhDev::new(&runner, paths);
    let error = dev.administer(&host, &access(), &AdminRequest::Edge(EdgeRequest::Status), false).unwrap_err();
    assert!(error.to_string().contains("W6"));
    assert!(runner.calls().is_empty());
}

#[test]
fn native_and_workstation_edge_help_is_offline_and_aligned() {
    let root = tempfile::tempdir().unwrap();
    let scopes: &[&[&str]] = &[
        &["edge"], &["edge", "status"], &["edge", "routes"],
        &["edge", "route"], &["edge", "route", "list"], &["edge", "route", "add"],
        &["edge", "route", "edit"], &["edge", "route", "show"], &["edge", "route", "remove"],
        &["edge", "test"], &["edge", "reload"], &["edge", "uninstall"], &["edge", "tls"], &["edge", "tls", "issue"],
        &["edge", "tls", "renew"], &["edge", "install"], &["edge", "install", "nginx"], &["edge", "install", "cloudflare"],
    ];
    for scope in scopes {
        for workstation in [false, true] {
            let mut command = Command::new(if workstation { env!("CARGO_BIN_EXE_ripuhdev") } else { env!("CARGO_BIN_EXE_ripuh") });
            if workstation { command.arg("unconfigured-host"); }
            let output = command.args(*scope).arg("--help").env("XDG_CONFIG_HOME", root.path()).env("APPDATA", root.path()).env_remove("HOME").output().unwrap();
            assert!(output.status.success(), "{scope:?}: {}", String::from_utf8_lossy(&output.stderr));
            let help = String::from_utf8_lossy(&output.stdout);
            assert!(help.contains("Usage:"));
            if *scope == ["edge", "route", "add"] {
                for flag in ["--app", "--upstream", "--tls"] { assert!(help.contains(flag)); }
                if workstation { assert!(help.contains("--admin-identity")); }
            }
            if *scope == ["edge", "install", "nginx"] { assert!(help.contains("--tls-email")); }
            if *scope == ["edge", "install", "cloudflare"] { assert!(help.contains("--credentials")); }
        }
    }
    assert!(!root.path().join("ripuh").exists());
}

#[cfg(unix)]
#[test]
fn workstation_cli_streams_remote_edge_output_and_preserves_exit_code() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), HostPlatform::Linux);
    let bin = root.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let ssh = bin.join("ssh");
    fs::write(&ssh, "#!/bin/sh\nprintf '%s\\n' \"$@\"\nprintf 'remote edge error\\n' >&2\nexit 42\n").unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ripuhdev"))
        .args(["test-host", "edge", "route", "add", "API.example.test", "--app", "my-api", "--upstream", "http://localhost:8080", "--admin-user", "admin"])
        .env("XDG_CONFIG_HOME", root.path()).env("PATH", &bin).output().unwrap();
    assert_eq!(output.status.code(), Some(42));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("sudo -n -v || exit 77"));
    assert!(stdout.contains("'edge' 'route' 'add' 'api.example.test' '--app' 'my-api' '--upstream' 'http://127.0.0.1:8080' '--tls' 'none'"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("remote edge error"));
}
