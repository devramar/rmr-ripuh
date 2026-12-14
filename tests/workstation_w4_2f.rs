//! W4.2f: preparation is local, preserves build output, and publishes ready last.
use flate2::{Compression, write::GzEncoder};
use ripuh::app::AppName;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::deployment::artifact::{
    ArtifactManifest, ArtifactName, inspect_artifact_for_runtime, sha256_file,
};
use ripuh::dev::{
    DevPaths, HostProfile, HostProfileName, HostRegistry, RipuhDev, UploadMetadata, prepare_upload,
};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

fn archive(entries: &[(&str, tar::EntryType, u32, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, kind, mode, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(*kind);
        header.set_mode(*mode);
        header.set_mtime(1_700_000_000);
        header.set_size(bytes.len() as u64);
        // Direct short-name field allows intentional hostile fixtures that the
        // safe tar builder's append_data would refuse to construct.
        assert!(name.len() < 100);
        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        header.set_cksum();
        builder.append(&header, *bytes).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn plain() -> Vec<u8> {
    archive(&[
        ("./", tar::EntryType::Directory, 0o755, b""),
        (
            "./dummy-api",
            tar::EntryType::Regular,
            0o755,
            b"#!/bin/sh\nexec java -jar dummy-api.jar\n",
        ),
        (
            "./dummy-api.jar",
            tar::EntryType::Regular,
            0o644,
            b"jar fixture",
        ),
        ("./assets/", tar::EntryType::Directory, 0o755, b""),
        (
            "./assets/config.txt",
            tar::EntryType::Regular,
            0o644,
            b"contents",
        ),
    ])
}

fn setup(root: &Path, runtime: Option<&str>) -> (DevPaths, HostProfile, AppName) {
    let paths = DevPaths::isolated(root.join("config"));
    let host = HostProfileName::parse("test-vm").unwrap();
    let identity = DeployIdentityName::parse("dev-pc").unwrap();
    let mut profile = HostProfile::new(&host, "192.0.2.10".to_owned(), 2222, &identity).unwrap();
    profile.runtime = runtime.map(str::to_owned);
    profile.platform = runtime.map(|value| {
        if value.starts_with("windows-") {
            HostPlatform::Windows
        } else {
            HostPlatform::Linux
        }
    });
    HostRegistry::new(paths.clone()).save(&profile).unwrap();
    fs::create_dir_all(paths.host_keys_dir(&host)).unwrap();
    let key = paths.private_key(&host, &identity);
    fs::write(&key, b"fake restricted key").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(key, fs::Permissions::from_mode(0o600)).unwrap();
    }
    (paths, profile, AppName::parse("dummy-api").unwrap())
}

fn manifest(path: &Path) -> ArtifactManifest {
    let name = ArtifactName::from_archive_path(path).unwrap();
    inspect_artifact_for_runtime(path, &name, &sha256_file(path).unwrap(), &name.runtime)
        .unwrap()
        .manifest
}

fn no_upload_drafts(paths: &DevPaths) {
    assert!(!fs::read_dir(&paths.root).unwrap().any(|item| {
        item.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("upload-")
    }));
}

#[test]
fn ordinary_file_keeps_original_and_normalizes_root_without_losing_modes() {
    let temp = tempfile::tempdir().unwrap();
    let (paths, profile, app) = setup(temp.path(), Some("linux-arm64"));
    let input = temp.path().join("build output.tar.gz");
    let original = plain();
    fs::write(&input, &original).unwrap();
    let metadata = UploadMetadata {
        version: Some("1.2.3".into()),
        git_commit: Some("5c82fe1".into()),
        ..Default::default()
    };
    let prepared =
        prepare_upload(&paths, &profile, &app, &input, &mut io::empty(), &metadata).unwrap();
    assert_eq!(prepared.name().base(), "dummy-api_1.2.3_linux-arm64");
    let manifest = manifest(prepared.path());
    assert_eq!(manifest.application, "dummy-api");
    assert_eq!(manifest.version, "1.2.3");
    assert_eq!(manifest.runtime, "linux-arm64");
    assert_eq!(manifest.configuration, "Release");
    assert_eq!(manifest.git_commit.as_deref(), Some("5c82fe1"));
    assert!(manifest.created_utc.ends_with('Z'));
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(
        fs::File::open(prepared.path()).unwrap(),
    ));
    let mut members = std::collections::BTreeMap::new();
    for entry in tar.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().replace('\\', "/");
        let mode = entry.header().mode().unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        members.insert(name.trim_end_matches('/').to_owned(), (mode, data));
    }
    assert_eq!(members["dummy-api"].0 & 0o777, 0o755);
    assert_eq!(members["dummy-api.jar"].1, b"jar fixture");
    assert_eq!(members["assets/config.txt"].1, b"contents");
    assert_eq!(members.len(), 5);
    assert_eq!(fs::read(&input).unwrap(), original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(prepared.path().parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    drop(tar);
    drop(prepared);
    no_upload_drafts(&paths);
}

#[test]
fn stdin_infers_metadata_or_accepts_explicit_runtime_without_admin_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let (paths, profile, app) = setup(temp.path(), None);
    let bytes = plain();
    let input = Path::new("-");
    assert!(
        prepare_upload(
            &paths,
            &profile,
            &app,
            input,
            &mut bytes.as_slice(),
            &UploadMetadata::default()
        )
        .unwrap_err()
        .to_string()
        .contains("--runtime")
    );
    let options = UploadMetadata {
        runtime: Some("linux-x64".into()),
        configuration: Some("Debug".into()),
        git_commit: Some("1234567".into()),
        ..Default::default()
    };
    let first = prepare_upload(
        &paths,
        &profile,
        &app,
        input,
        &mut bytes.as_slice(),
        &options,
    )
    .unwrap();
    let second = prepare_upload(
        &paths,
        &profile,
        &app,
        input,
        &mut bytes.as_slice(),
        &options,
    )
    .unwrap();
    assert_ne!(first.name().release, second.name().release);
    assert_eq!(manifest(first.path()).configuration, "Debug");
    assert_eq!(
        manifest(first.path()).git_commit.as_deref(),
        Some("1234567")
    );
    assert_eq!(manifest(first.path()).runtime, "linux-x64");
    drop(first);
    drop(second);
    no_upload_drafts(&paths);
}

fn canonical() -> Vec<u8> {
    archive(&[
        ("artifact.json", tar::EntryType::Regular, 0o644, br#"{"schema":1,"application":"dummy-api","version":"old","createdUtc":"2026-12-08T00:00:00Z","runtime":"linux-x64","configuration":"Release","gitCommit":"abcdef1"}"#),
        ("dummy-api", tar::EntryType::Regular, 0o755, b"executable"),
    ])
}

#[test]
fn canonical_manifest_is_preserved_and_flags_are_assertions() {
    let temp = tempfile::tempdir().unwrap();
    let (paths, profile, app) = setup(temp.path(), None);
    let bytes = canonical();
    let input = temp.path().join("dummy-api_old_linux-x64.tar.gz");
    fs::write(&input, &bytes).unwrap();
    let sidecar = temp.path().join("dummy-api_old_linux-x64.tar.gz.sha256");
    fs::write(
        &sidecar,
        format!(
            "{}  dummy-api_old_linux-x64.tar.gz\n",
            sha256_file(&input).unwrap()
        ),
    )
    .unwrap();
    let metadata = UploadMetadata {
        version: Some("old".into()),
        git_commit: Some("abcdef1".into()),
        ..Default::default()
    };
    let prepared =
        prepare_upload(&paths, &profile, &app, &input, &mut io::empty(), &metadata).unwrap();
    assert_eq!(fs::read(prepared.path()).unwrap(), bytes);
    drop(prepared);
    let prepared = prepare_upload(
        &paths,
        &profile,
        &app,
        Path::new("-"),
        &mut bytes.as_slice(),
        &metadata,
    )
    .unwrap();
    assert_eq!(fs::read(prepared.path()).unwrap(), bytes);
    drop(prepared);
    for options in [
        UploadMetadata {
            version: Some("different".into()),
            ..Default::default()
        },
        UploadMetadata {
            runtime: Some("linux-arm64".into()),
            ..Default::default()
        },
        UploadMetadata {
            configuration: Some("Debug".into()),
            ..Default::default()
        },
        UploadMetadata {
            git_commit: Some("1111111".into()),
            ..Default::default()
        },
    ] {
        assert!(
            prepare_upload(&paths, &profile, &app, &input, &mut io::empty(), &options).is_err()
        );
    }
    let wrong = AppName::parse("other-api").unwrap();
    assert!(
        prepare_upload(
            &paths,
            &profile,
            &wrong,
            &input,
            &mut io::empty(),
            &metadata
        )
        .unwrap_err()
        .to_string()
        .contains("application mismatch")
    );
    let mismatch = temp.path().join("dummy-api_wrong_linux-x64.tar.gz");
    fs::write(&mismatch, &bytes).unwrap();
    assert!(
        prepare_upload(
            &paths,
            &profile,
            &app,
            &mismatch,
            &mut io::empty(),
            &metadata
        )
        .is_err()
    );
    fs::write(&sidecar, "0".repeat(64)).unwrap();
    assert!(
        prepare_upload(&paths, &profile, &app, &input, &mut io::empty(), &metadata)
            .unwrap_err()
            .to_string()
            .contains("checksum")
    );
    no_upload_drafts(&paths);
}

#[test]
fn hostile_archives_and_truncated_gzip_fail_before_transfer() {
    let temp = tempfile::tempdir().unwrap();
    let (paths, profile, app) = setup(temp.path(), Some("linux-x64"));
    let host = HostProfileName::parse(profile.name).unwrap();
    let runner = RecordingCommandRunner::default();
    let dev = RipuhDev::new(&runner, paths.clone());
    let regular = tar::EntryType::Regular;
    let mut truncated = plain();
    truncated.truncate(truncated.len() - 6);
    let invalid = [
        Vec::new(),
        b"not a gzip archive".to_vec(),
        truncated,
        archive(&[("../escape", regular, 0o644, b"x")]),
        archive(&[("/absolute", regular, 0o644, b"x")]),
        archive(&[("./a/../b", regular, 0o644, b"x")]),
        archive(&[("a", regular, 0o644, b"x"), ("./a", regular, 0o644, b"y")]),
        archive(&[("a", regular, 0o644, b"x"), ("a/b", regular, 0o644, b"y")]),
        archive(&[("link", tar::EntryType::Symlink, 0o755, b"")]),
        archive(&[("link", tar::EntryType::Link, 0o755, b"")]),
        archive(&[("fifo", tar::EntryType::Fifo, 0o644, b"")]),
        archive(&[("artifact.json", regular, 0o644, b"invalid json")]),
        archive(&[
            ("artifact.json", regular, 0o644, b"{}"),
            ("./artifact.json", regular, 0o644, b"{}"),
        ]),
    ];
    for bytes in invalid {
        assert!(
            dev.upload_application(
                &host,
                &app,
                Path::new("-"),
                &mut bytes.as_slice(),
                &UploadMetadata::default(),
                None
            )
            .is_err()
        );
        assert!(runner.calls().is_empty());
        no_upload_drafts(&paths);
    }
    let options = UploadMetadata {
        runtime: Some("linux-arm64".into()),
        ..Default::default()
    };
    assert!(
        dev.upload_application(
            &host,
            &app,
            Path::new("-"),
            &mut plain().as_slice(),
            &options,
            None
        )
        .is_err()
    );
    assert!(runner.calls().is_empty());
    no_upload_drafts(&paths);
}

#[test]
fn restricted_transport_publishes_ready_last_and_cleans_up_after_failure() {
    let temp = tempfile::tempdir().unwrap();
    let (paths, profile, app) = setup(temp.path(), Some("linux-x64"));
    let host = HostProfileName::parse(profile.name).unwrap();
    let metadata = UploadMetadata {
        version: Some("v1".into()),
        ..Default::default()
    };
    let bytes = plain();
    for failed_index in [Some(0), Some(1), Some(2), None] {
        let runner = RecordingCommandRunner::with_outputs((0..3).map(|index| {
            if failed_index == Some(index) {
                CommandOutput::failure(1, b"transfer failed".to_vec())
            } else {
                CommandOutput::success(Vec::new())
            }
        }));
        let dev = RipuhDev::new(&runner, paths.clone());
        let result = dev.upload_application(
            &host,
            &app,
            Path::new("-"),
            &mut bytes.as_slice(),
            &metadata,
            None,
        );
        assert_eq!(result.is_ok(), failed_index.is_none());
        let calls = runner.calls();
        assert_eq!(calls.len(), failed_index.map_or(3, |index| index + 1));
        for spec in &calls {
            assert_eq!(spec.program(), "scp");
            assert!(spec.display().contains("deploy@192.0.2.10"));
            assert!(spec.display().contains("IdentitiesOnly=yes"));
            assert!(spec.display().contains("dev-pc"));
        }
        assert!(
            calls[0]
                .display()
                .contains("/incoming/payloads/dummy-api_v1_linux-x64.tar.gz")
        );
        if calls.len() > 1 {
            assert!(calls[1].display().contains(".tar.gz.sha256"));
        }
        if calls.len() == 3 {
            assert!(
                calls[2]
                    .display()
                    .contains("/incoming/ready/dummy-api_v1_linux-x64.ready")
            );
        }
        no_upload_drafts(&paths);
    }
}

#[test]
fn native_preparation_uses_host_runtime_without_a_profile() {
    let runtime = ripuh::deployment::host_runtime();
    if !matches!(
        runtime.as_str(),
        "linux-x64" | "linux-arm64" | "windows-x64"
    ) {
        return;
    }
    let app = AppName::parse("dummy-api").unwrap();
    let bytes = plain();
    let metadata = UploadMetadata {
        version: Some("local-v1".into()),
        git_commit: Some("abcdef1".into()),
        ..Default::default()
    };
    let prepared =
        ripuh::dev::prepare_local_upload(&app, Path::new("-"), &mut bytes.as_slice(), &metadata)
            .unwrap();
    assert_eq!(prepared.name().runtime, runtime);
    assert_eq!(
        manifest(prepared.path()).git_commit.as_deref(),
        Some("abcdef1")
    );
    let path = prepared.path().to_path_buf();
    drop(prepared);
    assert!(!path.exists());
    let wrong = if runtime == "linux-x64" {
        "linux-arm64"
    } else {
        "linux-x64"
    };
    let metadata = UploadMetadata {
        runtime: Some(wrong.into()),
        ..Default::default()
    };
    assert!(
        ripuh::dev::prepare_local_upload(&app, Path::new("-"), &mut bytes.as_slice(), &metadata)
            .is_err()
    );
}
