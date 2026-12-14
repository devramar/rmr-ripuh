//! Credential references, SSH argument resolution and non-destructive key generation.

use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfileName, RipuhDev, create_admin_keypair};
use ripuh::util::command::{CommandOutput, CommandRunner, CommandSpec, RecordingCommandRunner};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fake_key(path: &Path) {
    fs::write(path, "not a real private key; test fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn stored_references_and_cli_overrides_are_independent() {
    let temp = tempfile::tempdir().unwrap();
    let runner = RecordingCommandRunner::default();
    let paths = DevPaths::isolated(temp.path().join("config"));
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("my-server").unwrap();
    let deploy = DeployIdentityName::parse("dev-pc").unwrap();
    let profile = dev
        .add_host(&host, "192.0.2.10".to_owned(), 22, &deploy)
        .unwrap();
    assert!(profile.credentials.admin.is_none());
    let key = temp.path().join("admin key");
    let other = temp.path().join("other-key");
    fake_key(&key);
    fake_key(&other);
    dev.store_credentials(&host, "admin".to_owned(), &key)
        .unwrap();
    let profile = dev.host(&host).unwrap();
    let stored = AdminAccess::default().resolve(&profile).unwrap();
    assert_eq!(stored.user.as_deref(), Some("admin"));
    assert_eq!(stored.identity.as_ref(), Some(&key.canonicalize().unwrap()));
    let user_override = AdminAccess {
        user: Some("other".to_owned()),
        ..Default::default()
    }
    .resolve(&profile)
    .unwrap();
    assert_eq!(user_override.user.as_deref(), Some("other"));
    assert_eq!(user_override.identity, stored.identity);
    let key_override = AdminAccess {
        identity: Some(other.clone()),
        ..Default::default()
    }
    .resolve(&profile)
    .unwrap();
    assert_eq!(key_override.user, stored.user);
    assert_eq!(key_override.identity, Some(other));
    assert!(
        AdminAccess {
            no_stored_credentials: true,
            ..Default::default()
        }
        .resolve(&profile)
        .is_err()
    );
    let alias = AdminAccess {
        ssh_host: Some("other-host".to_owned()),
        ..Default::default()
    }
    .resolve(&profile)
    .unwrap();
    assert!(alias.user.is_none() && alias.identity.is_none());
    let serialized = fs::read_to_string(paths.host_file(&host)).unwrap();
    assert!(serialized.contains("[credentials.admin]"));
    assert!(!serialized.contains("not a real private key"));
    assert_eq!(dev.host(&host).unwrap(), profile);
    dev.forget_credentials(&host).unwrap();
    dev.forget_credentials(&host).unwrap();
    assert!(key.is_file());
    assert!(dev.host(&host).unwrap().credentials.admin.is_none());
    assert!(runner.calls().is_empty());
}

#[test]
fn stored_access_is_used_for_admin_ssh_but_not_deployment() {
    let temp = tempfile::tempdir().unwrap();
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"Linux".to_vec())]);
    let paths = DevPaths::isolated(temp.path().join("config"));
    let dev = RipuhDev::new(&runner, paths.clone());
    let host = HostProfileName::parse("my-server").unwrap();
    let deploy = DeployIdentityName::parse("dev-pc").unwrap();
    dev.add_host(&host, "192.0.2.10".to_owned(), 2222, &deploy)
        .unwrap();
    let key = temp.path().join("admin-key");
    fake_key(&key);
    dev.store_credentials(&host, "admin".to_owned(), &key)
        .unwrap();
    dev.probe_platform(&host, &AdminAccess::default()).unwrap();
    assert!(dev.host(&host).unwrap().credentials.admin.is_some());
    fs::create_dir_all(paths.host_keys_dir(&host)).unwrap();
    let deploy_key = paths.private_key(&host, &deploy);
    fake_key(&deploy_key);
    dev.test(&host, None).unwrap();
    let calls = runner.calls();
    assert_eq!(calls[0].program(), "ssh");
    assert!(
        calls[0]
            .args_ref()
            .iter()
            .any(|arg| arg == key.canonicalize().unwrap().as_os_str())
    );
    assert!(
        calls[0]
            .args_ref()
            .iter()
            .any(|arg| arg == "IdentitiesOnly=yes")
    );
    assert!(
        calls[0]
            .args_ref()
            .iter()
            .any(|arg| arg == "admin@192.0.2.10")
    );
    assert_eq!(calls[1].program(), "sftp");
    assert!(
        calls[1]
            .args_ref()
            .iter()
            .any(|arg| arg == deploy_key.as_os_str())
    );
    assert!(
        calls[1]
            .args_ref()
            .iter()
            .any(|arg| arg == "deploy@192.0.2.10")
    );
    assert!(
        !calls[1]
            .args_ref()
            .iter()
            .any(|arg| arg == key.canonicalize().unwrap().as_os_str())
    );
    fs::remove_file(&key).unwrap();
    assert!(dev.probe_platform(&host, &AdminAccess::default()).is_err());
    assert_eq!(runner.calls().len(), 2);
    assert!(dev.test(&host, None).is_ok());
}

struct KeygenFixture;
impl CommandRunner for KeygenFixture {
    fn run(&self, _: &CommandSpec) -> ripuh::Result<CommandOutput> {
        panic!("key generation must use terminal passthrough")
    }
    fn run_passthrough(&self, spec: &CommandSpec) -> ripuh::Result<CommandOutput> {
        assert_eq!(spec.program(), "ssh-keygen");
        let args = spec.args_ref();
        assert!(args.iter().any(|arg| arg == "ed25519"));
        let index = args.iter().position(|arg| arg == "-f").unwrap();
        let private = PathBuf::from(&args[index + 1]);
        fake_key(&private);
        fs::write(private.with_extension("pub"), b"fake-public-key")?;
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-N" && pair[1].is_empty())
        );
        Ok(CommandOutput::success(Vec::new()))
    }
}

#[test]
fn key_generation_publishes_pair_without_overwriting() {
    let temp = tempfile::tempdir().unwrap();
    let (private, public) =
        create_admin_keypair(&KeygenFixture, "my-admin", temp.path(), true).unwrap();
    assert!(private.is_file() && public.is_file());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
    let original = fs::read(&private).unwrap();
    assert!(create_admin_keypair(&KeygenFixture, "my-admin", temp.path(), true).is_err());
    assert_eq!(fs::read(&private).unwrap(), original);
    assert!(create_admin_keypair(&KeygenFixture, "../bad", temp.path(), true).is_err());
}

#[test]
fn credential_cli_works_without_ssh_connection() {
    let temp = tempfile::tempdir().unwrap();
    let key = temp.path().join("admin-key");
    fake_key(&key);
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ripuhdev"))
            .args(args)
            .env("XDG_CONFIG_HOME", temp.path())
            .env("APPDATA", temp.path())
            .output()
            .unwrap()
    };
    let key_str = key.to_str().unwrap();
    for args in [
        vec![
            "servers",
            "add",
            "my-server",
            "--host",
            "192.0.2.10",
            "--identity",
            "dev-pc",
        ],
        vec!["my-server", "credentials", "store", "admin", key_str],
        vec!["my-server", "credentials", "show"],
    ] {
        let output = invoke(&args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let show = invoke(&["my-server", "credentials", "show"]);
    assert!(String::from_utf8_lossy(&show.stdout).contains("Administrator: admin"));
    assert!(
        invoke(&["my-server", "credentials", "forget"])
            .status
            .success()
    );
    assert!(key.is_file());
    assert!(
        !invoke(&["util", "create-credentials", "my-key", "--non-interactive"])
            .status
            .success()
    );
}

#[test]
fn authentication_failure_does_not_retry_another_platform() {
    let temp = tempfile::tempdir().unwrap();
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::failure(
        255,
        b"Permission denied (publickey).".to_vec(),
    )]);
    let dev = RipuhDev::new(&runner, DevPaths::isolated(temp.path()));
    let host = HostProfileName::parse("my-server").unwrap();
    let deploy = DeployIdentityName::parse("dev-pc").unwrap();
    dev.add_host(&host, "192.0.2.10".to_owned(), 22, &deploy)
        .unwrap();
    let admin = AdminAccess {
        user: Some("admin".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        dev.probe_platform(&host, &admin).unwrap_err().to_string(),
        "Authentication failed"
    );
    assert_eq!(runner.calls().len(), 1);
}
