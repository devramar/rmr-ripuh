use flate2::write::GzEncoder;
use flate2::Compression;
use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::deployment::{host_runtime, sha256_file, ReleaseStore};
use ripuh::privilege::PrivilegedOperations;
use ripuh::util::command::RecordingCommandRunner;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

fn raw(paths: &RipuhPaths) -> RawAppConfig {
    let name = AppName::parse("test-app").unwrap();
    RawAppConfig {
        schema: 1,
        name: "test-app".into(),
        description: String::new(),
        install_root: paths.apps_root.join("test-app"),
        entrypoint: PathBuf::from("app"),
        service_user: name.service_user_name(),
        environment_file: paths.env_dir.join("test-app.env"),
        keep_releases: 5,
        health: None,
    }
}

fn make_ingress(
    paths: &RipuhPaths,
    version: &str,
) -> (PathBuf, PathBuf, PathBuf) {
    fs::create_dir_all(&paths.incoming_payloads_dir).unwrap();
    fs::create_dir_all(&paths.incoming_ready_dir).unwrap();

    let base = format!("test-app_{version}_{}", host_runtime());
    let archive = paths
        .incoming_payloads_dir
        .join(format!("{base}.tar.gz"));
    let file = fs::File::create(&archive).unwrap();
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let manifest = serde_json::json!({
        "schema": 1,
        "application": "test-app",
        "version": version,
        "createdUtc": "2026-10-16T00:00:00Z",
        "runtime": host_runtime(),
        "configuration": "Release",
    });

    for (name, bytes, mode) in [
        (
            "artifact.json",
            serde_json::to_vec(&manifest).unwrap(),
            0o644,
        ),
        ("app", b"#!/bin/sh\nexit 0\n".to_vec(), 0o755),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder
            .append_data(&mut header, name, Cursor::new(bytes))
            .unwrap();
    }

    // Finish gzip before hashing; otherwise the footer could change the bytes after the digest.
    let encoder = builder.into_inner().unwrap();
    encoder.finish().unwrap();

    let checksum = paths
        .incoming_payloads_dir
        .join(format!("{base}.tar.gz.sha256"));
    fs::write(
        &checksum,
        format!(
            "{}  {}\n",
            sha256_file(&archive).unwrap(),
            archive.file_name().unwrap().to_string_lossy()
        ),
    )
    .unwrap();

    let ready = paths.incoming_ready_dir.join(format!("{base}.ready"));
    fs::write(&ready, b"").unwrap();
    (archive, checksum, ready)
}

#[test]
fn ready_marker_deploys_and_drains_ingress() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    AppRegistry::new(paths.clone())
        .register(raw(&paths))
        .unwrap();
    let (archive, checksum, ready) = make_ingress(&paths, "v1");

    let runner = RecordingCommandRunner::default();
    let processed = PrivilegedOperations::new(&runner, paths.clone())
        .process_updater()
        .unwrap();

    assert_eq!(processed, 1);
    assert!(!archive.exists());
    assert!(!checksum.exists());
    assert!(!ready.exists());

    let app = AppRegistry::new(paths)
        .load(&AppName::parse("test-app").unwrap())
        .unwrap();
    assert_eq!(
        ReleaseStore::current_release(&app)
            .unwrap()
            .unwrap()
            .as_str(),
        "v1"
    );
}

#[test]
fn invalid_checksum_is_quarantined() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    AppRegistry::new(paths.clone())
        .register(raw(&paths))
        .unwrap();
    let (_archive, checksum, ready) = make_ingress(&paths, "v1");
    fs::write(&checksum, "0".repeat(64)).unwrap();

    let runner = RecordingCommandRunner::default();
    let _ = PrivilegedOperations::new(&runner, paths.clone()).process_updater();

    assert!(!ready.exists());
    assert_eq!(ripuh::updater::status(&paths).unwrap().quarantined, 1);
}

#[test]
fn systemd_path_uses_ready_directory() {
    let paths = RipuhPaths::production();
    let unit = ripuh::updater::systemd::render_path_unit(&paths);
    assert!(unit.contains("DirectoryNotEmpty=/srv/ripuh/incoming/ready"));
    assert!(unit.contains("ripuh-updater.service"));
}

#[cfg(unix)]
#[test]
fn deploy_owned_symlink_payload_is_rejected_and_quarantined() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    AppRegistry::new(paths.clone())
        .register(raw(&paths))
        .unwrap();
    fs::create_dir_all(&paths.incoming_payloads_dir).unwrap();
    fs::create_dir_all(&paths.incoming_ready_dir).unwrap();

    let base = format!("test-app_v1_{}", host_runtime());
    let victim = temp.path().join("victim.tar.gz");
    fs::write(&victim, b"not an artifact").unwrap();

    let archive = paths
        .incoming_payloads_dir
        .join(format!("{base}.tar.gz"));
    symlink(&victim, &archive).unwrap();

    let checksum = paths
        .incoming_payloads_dir
        .join(format!("{base}.tar.gz.sha256"));
    fs::write(&checksum, format!("{}\n", sha256_file(&victim).unwrap())).unwrap();

    let ready = paths.incoming_ready_dir.join(format!("{base}.ready"));
    fs::write(&ready, b"").unwrap();

    let runner = RecordingCommandRunner::default();
    let processed = PrivilegedOperations::new(&runner, paths.clone())
        .process_updater()
        .unwrap();

    assert_eq!(processed, 0);
    assert!(!ready.exists());
    assert!(!archive.exists());
    assert_eq!(ripuh::updater::status(&paths).unwrap().quarantined, 1);
}

#[test]
fn malformed_directory_ready_marker_is_drained_to_quarantine() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    fs::create_dir_all(&paths.incoming_ready_dir).unwrap();
    let malformed = paths.incoming_ready_dir.join("not-an-artifact.ready");
    fs::create_dir(&malformed).unwrap();

    let runner = RecordingCommandRunner::default();
    let processed = PrivilegedOperations::new(&runner, paths.clone())
        .process_updater()
        .unwrap();

    assert_eq!(processed, 0);
    assert!(!malformed.exists());
    assert_eq!(ripuh::updater::status(&paths).unwrap().quarantined, 1);
}

#[test]
fn updater_refuses_recursive_processing_from_hook_context() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::default();

    let result = PrivilegedOperations::with_hook_depth(&runner, paths, 1).process_updater();
    assert!(result.is_err());
}
