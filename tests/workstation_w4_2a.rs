//! Offline CLI acceptance: scope-aware help, local profile compatibility and safe dispatch.

use std::process::{Command, Output};

fn invoke(args: &[&str], root: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ripuhdev"))
        .args(args)
        .env("XDG_CONFIG_HOME", root)
        .env("APPDATA", root)
        .env_remove("HOME")
        .output()
        .expect("launch ripuhdev")
}

fn text(output: &[u8]) -> String {
    String::from_utf8_lossy(output).into_owned()
}

#[test]
fn help_is_available_offline_at_all_scopes() {
    let root = tempfile::tempdir().unwrap();
    let scopes: &[&[&str]] = &[
        &["--help"],
        &["util", "--help"],
        &["util", "bootstrap", "--help"],
        &["util", "create-credentials", "--help"],
        &["servers", "--help"],
        &["servers", "add", "--help"],
        &["servers", "remove", "--help"],
        &["missing-server", "--help"],
        &["missing-server", "status", "--help"],
        &["missing-server", "doctor", "--help"],
        &["missing-server", "credentials", "--help"],
        &["missing-server", "credentials", "store", "--help"],
        &["missing-server", "identity", "--help"],
        &["missing-server", "identity", "authorise", "--help"],
        &["missing-server", "service", "--help"],
        &["missing-server", "service", "create", "--help"],
        &["missing-server", "my-api", "--help"],
        &["missing-server", "my-api", "upload", "--help"],
        &["missing-server", "my-api", "logs", "--help"],
        &["missing-server", "my-api", "config", "--help"],
        &["missing-server", "my-api", "config", "edit", "--help"],
        &["missing-server", "my-api", "version", "--help"],
        &["missing-server", "my-api", "version", "set", "--help"],
    ];
    for scope in scopes {
        let output = invoke(scope, root.path());
        assert!(
            output.status.success(),
            "{scope:?}: {}",
            text(&output.stderr)
        );
        assert!(text(&output.stdout).contains("Usage:"), "{scope:?}");
    }
    assert!(!root.path().join("ripuh").exists());
    let output = invoke(&["--help"], root.path());
    assert!(text(&output.stdout).contains("Append --help at any command level"));
    assert!(text(&output.stdout).contains("ripuhdev --quickstart"));
    let output = invoke(&["--quickstart"], root.path());
    assert!(output.status.success());
    let guide = text(&output.stdout);
    assert!(guide.contains("NEW MACHINE SETUP"));
    assert!(!guide.to_ascii_lowercase().contains("ramar"));
    assert!(!guide.contains("cargo build"));
    assert!(!root.path().join("ripuh").exists());
}

#[test]
fn local_profiles_are_compatible_and_reserved_names_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let args = [
        "servers",
        "add",
        "my-server",
        "--host",
        "192.0.2.1",
        "--identity",
        "dev-pc",
    ];
    let output = invoke(&args, root.path());
    assert!(output.status.success(), "{}", text(&output.stderr));
    let output = invoke(&["my-server", "status"], root.path());
    assert!(output.status.success());
    assert!(text(&output.stdout).contains("192.0.2.1:22"));
    let output = invoke(&["servers", "list"], root.path());
    assert!(text(&output.stdout).contains("my-server"));
    // New parser does not change the old profile schema.
    let profile = root.path().join("ripuh/hosts/my-server.toml");
    let original = std::fs::read_to_string(profile).unwrap();
    let parsed: ripuh::dev::HostProfile = toml::from_str(&original).unwrap();
    assert_eq!(parsed.schema, 1);
    assert_eq!(parsed.default_identity, "dev-pc");
    for name in ["util", "servers", "Help", "../bad"] {
        let output = invoke(
            &[
                "servers",
                "add",
                name,
                "--host",
                "192.0.2.1",
                "--identity",
                "dev-pc",
            ],
            root.path(),
        );
        assert!(!output.status.success(), "accepted {name}");
    }
    let output = invoke(&["my-server", "service", "create", "status"], root.path());
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("reserved"));
    let output = invoke(&["servers", "remove", "my-server"], root.path());
    assert!(output.status.success());
    assert!(!root.path().join("ripuh/hosts/my-server.toml").exists());
}

#[test]
fn pending_and_invalid_operations_fail_without_remote_access() {
    let root = tempfile::tempdir().unwrap();
    for args in [
        vec!["util", "bootstrap"],
        vec!["my-server", "service", "create", "my-api"],
        vec![
            "my-server",
            "my-api",
            "version",
            "set",
            "1.0.0",
            "--restart-now",
        ],
        vec!["my-server", "my-api", "upload", "-", "--version", "1.0.0"],
    ] {
        let output = invoke(&args, root.path());
        assert!(!output.status.success(), "{args:?}");
        assert!(
            text(&output.stderr).contains("not yet implemented"),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }
    let output = invoke(
        &[
            "my-server",
            "my-api",
            "upload",
            "wrong-api_1.0.0_linux-x64.tar.gz",
        ],
        root.path(),
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("artifact application mismatch"));
    let output = invoke(
        &[
            "my-server",
            "my-api",
            "upload",
            "artifact.tar.gz",
            "--admin-user",
            "root",
        ],
        root.path(),
    );
    assert_eq!(output.status.code(), Some(2));
    let output = invoke(&["my-server", "my-api", "health"], root.path());
    assert_eq!(output.status.code(), Some(2));
    assert!(!root.path().join("ripuh").exists());
}
