//! E1e operator-facing help and package upgrade isolation.
use ripuh::platform::AptPackageManager;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::process::Command;

#[test]
fn installed_dependencies_do_not_invoke_apt() {
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"installed".to_vec()),
        CommandOutput::success(b"installed".to_vec()),
    ]);
    AptPackageManager::new(&runner).ensure_installed(&["openssh-server", "sudo"]).unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|call| call.program() == "dpkg-query"));
}

#[test]
fn missing_dependencies_only_are_installed_without_requesting_upgrades() {
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"installed".to_vec()),
        CommandOutput::failure(1, b"missing package".to_vec()),
        CommandOutput::success(b"config-files".to_vec()),
    ]);
    AptPackageManager::new(&runner).ensure_installed(&["openssh-server", "sudo", "coreutils"]).unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 5);
    assert_eq!(calls[3].display(), "apt-get update");
    assert_eq!(calls[4].display(), "apt-get install -y --no-upgrade -- sudo coreutils");
}

#[test]
fn broken_package_state_or_query_error_fails_before_apt() {
    for result in [CommandOutput::success(b"half-configured".to_vec()), CommandOutput::failure(2, b"broken database".to_vec())] {
        let runner = RecordingCommandRunner::with_outputs([result]);
        assert!(AptPackageManager::new(&runner).ensure_installed(&["openssh-server"]).is_err());
        assert_eq!(runner.calls().len(), 1);
    }
}

#[test]
fn route_help_explains_constraints_and_uses_generic_examples() {
    for (binary, scope) in [
        (env!("CARGO_BIN_EXE_ripuh"), vec!["edge", "route", "add", "--help"]),
        (env!("CARGO_BIN_EXE_ripuhdev"), vec!["example-remote", "edge", "route", "add", "--help"]),
    ] {
        let output = Command::new(binary).args(scope).env_remove("HOME").env_remove("APPDATA").output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let help = String::from_utf8_lossy(&output.stdout);
        let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
        for text in ["DNS hostname", "example-api", "http://127.0.0.1:8080", "none or auto", "Example:"] {
            assert!(help.contains(text), "missing {text}: {help}");
        }
    }
}

#[test]
fn update_and_cloudflare_help_describe_local_inputs() {
    for (scope, expected) in [
        (vec!["example-remote", "update", "--help"], "matching the remote architecture"),
        (vec!["example-remote", "edge", "install", "cloudflare", "--help"], "not cert.pem"),
        (vec!["example-remote", "edge", "uninstall", "--help"], "preserves packages, applications, and desired routes"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_ripuhdev")).args(scope).env_remove("HOME").env_remove("APPDATA").output().unwrap();
        assert!(output.status.success());
        let help = String::from_utf8_lossy(&output.stdout);
        // Clap may wrap text at a terminal-dependent column width.
        let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(help.contains(expected), "missing {expected}: {help}");
        assert!(help.contains("Example: ripuhdev example-remote"));
    }
}
