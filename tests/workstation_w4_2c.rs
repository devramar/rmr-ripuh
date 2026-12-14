//! Offline regression tests for guided bootstrap's trust and publication boundaries.

use flate2::{Compression, write::GzEncoder};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{
    AdminAccess, AdminCredentials, DevPaths, HostProfile, HostProfileName, InitOptions,
    InitialAuth, RipuhDev, authorise_admin_key, inspect_bootstrap_package, probe_bootstrap,
    verify_bootstrap_key, verify_bootstrap_sudo,
};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;
use std::path::Path;
use std::process::Command;

fn profile() -> HostProfile {
    HostProfile::new(
        &HostProfileName::parse("my-server").unwrap(),
        "192.0.2.10".to_owned(),
        2222,
        &DeployIdentityName::parse("dev-pc").unwrap(),
    )
    .unwrap()
}

fn key(path: &Path) {
    fs::write(path, "private test fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

const PUBLIC: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGJha2VkZXBsb3ltZW50a2V5MTIzNDU2Nzg5MA== test's-key";

#[test]
fn password_probe_is_read_only_and_does_not_use_a_private_key_or_password_argument() {
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(
        b"Linux x86_64\nubuntu\n".to_vec(),
    )]);
    assert_eq!(
        probe_bootstrap(&runner, &profile(), "admin", &InitialAuth::Password).unwrap(),
        "linux-x64"
    );
    let calls = runner.calls();
    let args = calls[0].args_ref();
    assert!(args.iter().any(|arg| arg == "PubkeyAuthentication=no"));
    assert!(args.iter().any(|arg| arg == "StrictHostKeyChecking=ask"));
    assert!(args.iter().any(|arg| arg == "ControlPath=none"));
    assert!(args.iter().any(|arg| arg == "2222"));
    assert!(!args.iter().any(|arg| arg == "-i"));
    assert!(calls[0].stdin_ref().is_none());
    assert!(calls[0].env_ref().is_empty());
    assert!(calls[0].display().contains("uname -sm"));
    assert!(!calls[0].display().contains("authorized_keys"));
}

#[test]
fn initial_auth_failure_does_not_fall_back_and_other_targets_are_rejected() {
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::failure(
        255,
        b"Permission denied (password).".to_vec(),
    )]);
    assert_eq!(
        probe_bootstrap(&runner, &profile(), "admin", &InitialAuth::Password)
            .unwrap_err()
            .to_string(),
        "Authentication failed"
    );
    assert_eq!(runner.calls().len(), 1);
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(
        b"Linux aarch64\nubuntu\n".to_vec(),
    )]);
    assert_eq!(
        probe_bootstrap(&runner, &profile(), "admin", &InitialAuth::Agent).unwrap(),
        "linux-arm64"
    );
    assert!(
        runner.calls()[0]
            .args_ref()
            .iter()
            .any(|arg| arg == "IdentityFile=none")
    );
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(
        b"Linux x86_64\ndebian\n".to_vec(),
    )]);
    assert!(probe_bootstrap(&runner, &profile(), "admin", &InitialAuth::Password).is_err());
    assert_eq!(runner.calls().len(), 1);
}

#[test]
fn authorisation_appends_only_public_material_and_verification_uses_key_only() {
    let temp = tempfile::tempdir().unwrap();
    let private = temp.path().join("admin");
    let public = temp.path().join("admin.pub");
    key(&private);
    fs::write(&public, PUBLIC).unwrap();
    let runner = RecordingCommandRunner::default();
    authorise_admin_key(
        &runner,
        &profile(),
        "admin",
        &InitialAuth::Password,
        &public,
    )
    .unwrap();
    verify_bootstrap_key(&runner, &profile(), "admin", &private).unwrap();
    verify_bootstrap_sudo(&runner, &profile(), "admin", &private).unwrap();
    let calls = runner.calls();
    let script = calls[0].args_ref().last().unwrap().to_string_lossy();
    assert!(script.contains("grep -Fqx"));
    assert!(script.contains(">> \"$HOME/.ssh/authorized_keys\""));
    assert!(script.contains("test'\"'\"'s-key"));
    assert!(!script.contains("private test fixture"));
    for call in &calls[1..] {
        let args = call.args_ref();
        assert!(args.iter().any(|arg| arg == "StrictHostKeyChecking=yes"));
        assert!(args.iter().any(|arg| arg == "PasswordAuthentication=no"));
        assert!(args.iter().any(|arg| arg == "IdentitiesOnly=yes"));
        assert!(args.iter().any(|arg| arg == private.as_os_str()));
    }
    assert_eq!(calls[2].args_ref().last().unwrap(), "sudo -v");
    assert!(calls[2].args_ref().iter().any(|arg| arg == "-tt"));
    fs::write(&public, "not a public key").unwrap();
    assert!(
        authorise_admin_key(
            &runner,
            &profile(),
            "admin",
            &InitialAuth::Password,
            &public
        )
        .is_err()
    );
    assert_eq!(runner.calls().len(), 3);
}

fn package(path: &Path) {
    let file = fs::File::create(path).unwrap();
    let mut builder = tar::Builder::new(GzEncoder::new(file, Compression::default()));
    let manifest = br#"{"schema":1,"name":"ripuh","version":"1.0.0","runtime":"linux-x64"}"#;
    for (name, content) in [
        ("manifest.json", &manifest[..]),
        ("INSTALL", b"fixture".as_slice()),
        ("ripuh", b"fixture".as_slice()),
        ("ripuh-host", b"fixture".as_slice()),
        ("ripuh-priv", b"fixture".as_slice()),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(content.len() as u64);
        header.set_cksum();
        builder
            .append_data(
                &mut header,
                format!("ripuh_1.0.0_linux-x64/{name}"),
                content,
            )
            .unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
}

#[test]
fn local_distribution_is_checked_before_bootstrap() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("package.tar.gz");
    package(&path);
    assert_eq!(
        inspect_bootstrap_package(&path, "linux-x64").unwrap(),
        "1.0.0"
    );
    assert!(inspect_bootstrap_package(&path, "linux-arm64").is_err());
    fs::write(
        temp.path().join("package.tar.gz.sha256"),
        format!("{}  package.tar.gz\n", "0".repeat(64)),
    )
    .unwrap();
    assert!(
        inspect_bootstrap_package(&path, "linux-x64")
            .unwrap_err()
            .to_string()
            .contains("checksum")
    );
}

#[test]
fn failed_sftp_does_not_publish_new_profile_and_retry_preserves_keys() {
    let temp = tempfile::tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let name = HostProfileName::parse("my-server").unwrap();
    let identity = DeployIdentityName::parse("dev-pc").unwrap();
    fs::create_dir_all(paths.host_keys_dir(&name)).unwrap();
    let deploy_key = paths.private_key(&name, &identity);
    key(&deploy_key);
    fs::write(paths.public_key(&name, &identity), PUBLIC).unwrap();
    let admin_key = temp.path().join("admin");
    key(&admin_key);
    let mut profile = profile();
    profile.platform = Some(HostPlatform::Linux);
    profile.runtime = Some("linux-x64".to_owned());
    profile.credentials.admin = Some(AdminCredentials {
        user: "admin".to_owned(),
        identity: admin_key.canonicalize().unwrap(),
    });
    let admin = AdminAccess {
        direct: true,
        ..Default::default()
    };
    let path = temp.path().join("package.tar.gz");
    package(&path);
    let options = InitOptions {
        server_package: Some(&path),
        ..Default::default()
    };
    let mut outputs = vec![CommandOutput::success(Vec::new()); 5];
    outputs.push(CommandOutput::failure(255, b"Permission denied".to_vec()));
    let runner = RecordingCommandRunner::with_outputs(outputs);
    let dev = RipuhDev::new(&runner, paths.clone());
    assert!(
        dev.init_prepared(profile.clone(), &admin, options.clone())
            .is_err()
    );
    assert!(!paths.host_file(&name).exists());
    assert!(deploy_key.is_file());
    assert_eq!(runner.calls().last().unwrap().program(), "sftp");
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths);
    dev.init_prepared(profile.clone(), &admin, options).unwrap();
    assert_eq!(dev.host(&name).unwrap(), profile);
    assert!(
        !runner
            .calls()
            .iter()
            .any(|call| call.program() == "ssh-keygen")
    );
}

#[test]
fn wizard_requires_terminal_and_quickstart_is_updated() {
    let root = tempfile::tempdir().unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ripuhdev"))
            .args(args)
            .env("XDG_CONFIG_HOME", root.path())
            .env("APPDATA", root.path())
            .output()
            .unwrap()
    };
    let output = invoke(&["util", "bootstrap"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("requires a terminal"));
    assert!(!root.path().join("ripuh").exists());
    let output = invoke(&["--quickstart"]);
    assert!(output.status.success());
    let guide = String::from_utf8_lossy(&output.stdout);
    assert!(guide.contains("ripuhdev util bootstrap"));
    assert!(!guide.contains("ssh-copy-id"));
    assert!(!guide.to_lowercase().contains("ramar"));
}
