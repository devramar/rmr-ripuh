//! Replacement-safe workstation update reuses installer without key authorisation.
use flate2::{Compression, write::GzEncoder};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfile, HostProfileName, HostRegistry, RipuhDev};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::{fs, path::Path, process::Command};

fn package(path: &Path) {
    let mut builder = tar::Builder::new(GzEncoder::new(fs::File::create(path).unwrap(), Compression::default()));
    for (name, content) in [
        ("manifest.json", br#"{"schema":1,"name":"ripuh","version":"1.0.0","runtime":"linux-x64"}"#.as_slice()),
        ("INSTALL", b"fixture".as_slice()), ("ripuh", b"fixture".as_slice()),
        ("ripuh-host", b"fixture".as_slice()), ("ripuh-priv", b"fixture".as_slice()),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(content.len() as u64);
        header.set_cksum();
        builder.append_data(&mut header, format!("ripuh_1.0.0_linux-x64/{name}"), content).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
}
fn fixture(root: &Path) -> (DevPaths, HostProfileName) {
    let paths = DevPaths::isolated(root.join("ripuh"));
    let host = HostProfileName::parse("test-host").unwrap();
    let mut profile = HostProfile::new(&host, "192.0.2.10".into(), 2222, &DeployIdentityName::parse("dev-pc").unwrap()).unwrap();
    profile.platform = Some(HostPlatform::Linux);
    profile.runtime = Some("linux-x64".into());
    HostRegistry::new(paths.clone()).save(&profile).unwrap();
    (paths, host)
}
fn access() -> AdminAccess { AdminAccess { user: Some("admin".into()), ..Default::default() } }

#[test]
fn update_probes_runtime_verifies_package_and_does_not_reauthorise_or_save_profile() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = fixture(root.path());
    let before = fs::read(paths.host_file(&host)).unwrap();
    let archive = root.path().join("release.tar.gz");
    package(&archive);
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"Linux x86_64\nubuntu\n".to_vec())]);
    let dev = RipuhDev::new(&runner, paths.clone());
    dev.update_server(&host, &access(), &archive, false).unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 5);
    assert!(calls[0].display().contains("test -x /usr/local/bin/ripuh"));
    assert!(calls[1].display().contains("mkdir -m 700"));
    assert_eq!(calls[2].program(), "scp");
    let command = calls[3].args_ref().last().unwrap().to_string_lossy();
    assert!(command.contains("sha256sum -c -"));
    assert!(command.contains("exec sudo -n -- ./INSTALL --skip-system-upgrade --non-interactive"));
    assert!(calls[4].display().contains("rm -rf --"));
    assert!(calls.iter().all(|call| !call.display().contains("deploy.pub") && !call.display().contains("deploy-authorized-key") && !call.display().contains("--deploy-identity")));
    assert_eq!(fs::read(paths.host_file(&host)).unwrap(), before);
    assert_eq!(fs::read_dir(&paths.keys_dir).unwrap().count(), 0);
}

#[test]
fn wrong_runtime_fails_before_transfer_and_remote_failure_still_cleans_up() {
    let root = tempfile::tempdir().unwrap();
    let (paths, host) = fixture(root.path());
    let archive = root.path().join("release.tar.gz");
    package(&archive);
    let runner = RecordingCommandRunner::with_outputs([CommandOutput::success(b"Linux aarch64\nubuntu\n".to_vec())]);
    assert!(RipuhDev::new(&runner, paths.clone()).update_server(&host, &access(), &archive, false).is_err());
    assert_eq!(runner.calls().len(), 1);
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"Linux x86_64\nubuntu\n".to_vec()),
        CommandOutput::success(Vec::new()), CommandOutput::success(Vec::new()),
        CommandOutput::failure(42, Vec::new()), CommandOutput::success(Vec::new()),
    ]);
    let error = RipuhDev::new(&runner, paths).update_server(&host, &access(), &archive, true).unwrap_err();
    assert!(matches!(error, ripuh::RipuhError::RemoteAdministration { code: 42, .. }));
    assert!(runner.calls().last().unwrap().display().contains("rm -rf --"));
}

#[test]
fn update_help_is_available_offline() {
    let output = Command::new(env!("CARGO_BIN_EXE_ripuhdev"))
        .args(["unconfigured-host", "update", "--help"]).env_remove("HOME").env_remove("APPDATA").output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("--server-package"));
}
