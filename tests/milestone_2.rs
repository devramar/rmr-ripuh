use flate2::Compression;
use flate2::write::GzEncoder;
use ripuh::app::{AppConfig, AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::deployment::{
    ArtifactName, AssumeHealthy, DeploymentEngine, NoopDeploymentEvents, ReleaseStore, sha256_file,
};
use ripuh::platform::{LogOptions, ServiceManager, ServiceStatus};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn raw(paths: &RipuhPaths, name: &str) -> RawAppConfig {
    let app = AppName::parse(name).unwrap();
    RawAppConfig {
        schema: 1,
        name: name.to_owned(),
        description: String::new(),
        install_root: paths.apps_root.join(name),
        entrypoint: PathBuf::from("bin/app"),
        service_user: app.service_user_name(),
        environment_file: paths.env_dir.join(format!("{name}.env")),
        keep_releases: 3,
        health: None,
    }
}

#[derive(Default)]
struct FakeServices {
    actions: Mutex<Vec<&'static str>>,
}

impl ServiceManager for FakeServices {
    fn status(&self, _app: &AppConfig) -> ripuh::Result<ServiceStatus> {
        Ok(ServiceStatus {
            active_state: "active".into(),
            sub_state: "running".into(),
            unit_file_state: "enabled".into(),
            main_pid: Some(1),
        })
    }

    fn start(&self, _app: &AppConfig) -> ripuh::Result<()> {
        self.actions.lock().unwrap().push("start");
        Ok(())
    }

    fn stop(&self, _app: &AppConfig) -> ripuh::Result<()> {
        self.actions.lock().unwrap().push("stop");
        Ok(())
    }

    fn restart(&self, _app: &AppConfig) -> ripuh::Result<()> {
        self.actions.lock().unwrap().push("restart");
        Ok(())
    }

    fn enable(&self, _app: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }

    fn disable(&self, _app: &AppConfig) -> ripuh::Result<()> {
        Ok(())
    }

    fn logs(&self, _app: &AppConfig, _options: &LogOptions) -> ripuh::Result<()> {
        Ok(())
    }
}

fn add_file(builder: &mut tar::Builder<GzEncoder<fs::File>>, path: &str, bytes: &[u8], mode: u32) {
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(mode);
    header.set_cksum();
    builder
        .append_data(&mut header, path, Cursor::new(bytes))
        .unwrap();
}

fn artifact(path: &Path, app: &str, version: &str) {
    let file = fs::File::create(path).unwrap();
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let runtime = ripuh::deployment::host_runtime();
    let manifest = serde_json::json!({
        "schema": 1,
        "application": app,
        "version": version,
        "createdUtc": "2026-10-16T00:00:00Z",
        "runtime": runtime,
        "configuration": "Release",
        "gitCommit": "abc",
    });

    add_file(
        &mut builder,
        "artifact.json",
        serde_json::to_string(&manifest).unwrap().as_bytes(),
        0o644,
    );
    add_file(&mut builder, "bin/app", b"#!/bin/sh\nexit 0\n", 0o755);
    builder.finish().unwrap();
}

#[test]
fn valid_artifact_deploys_to_immutable_release_and_active_marker() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    AppRegistry::new(paths.clone())
        .register(raw(&paths, "test-app"))
        .unwrap();

    let runtime = ripuh::deployment::host_runtime();
    let archive = temp
        .path()
        .join(format!("test-app_2026-10-16_0800_{runtime}.tar.gz"));
    artifact(&archive, "test-app", "2026-10-16_0800");

    let checksum = sha256_file(&archive).unwrap();
    let name = ArtifactName::from_archive_path(&archive).unwrap();
    let services = FakeServices::default();
    DeploymentEngine::new(
        paths.clone(),
        &services,
        &AssumeHealthy,
        &NoopDeploymentEvents,
    )
    .deploy(&name.app, &name, &archive, &checksum)
    .unwrap();

    let config = AppRegistry::new(paths).load(&name.app).unwrap();
    assert_eq!(
        ReleaseStore::current_release(&config)
            .unwrap()
            .unwrap()
            .as_str(),
        "2026-10-16_0800"
    );
    assert!(
        config
            .install_root
            .join("releases/2026-10-16_0800/bin/app")
            .is_file()
    );
    assert_eq!(services.actions.lock().unwrap().as_slice(), &["restart"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for relative in ["releases/2026-10-16_0800", "releases/2026-10-16_0800/bin"] {
            let mode = std::fs::metadata(config.install_root.join(relative))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }
}

#[test]
fn artifact_rejects_checksum_mismatch() {
    let temp = tempfile::tempdir().unwrap();
    let runtime = ripuh::deployment::host_runtime();
    let archive = temp.path().join(format!("test-app_v1_{runtime}.tar.gz"));
    artifact(&archive, "test-app", "v1");

    let name = ArtifactName::from_archive_path(&archive).unwrap();
    assert!(
        ripuh::deployment::artifact::inspect_artifact(&archive, &name, &"0".repeat(64)).is_err()
    );
}

#[test]
fn artifact_rejects_parent_traversal_member() {
    let temp = tempfile::tempdir().unwrap();
    let runtime = ripuh::deployment::host_runtime();
    let archive = temp.path().join(format!("test-app_v1_{runtime}.tar.gz"));

    let file = fs::File::create(&archive).unwrap();
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_size(4);
    header.set_mode(0o644);
    header.set_cksum();

    // `set_path` correctly rejects traversal, so write the hostile header bytes directly.
    header.as_mut_bytes()[..7].copy_from_slice(b"../evil");
    builder.append(&header, Cursor::new(b"evil")).unwrap();
    builder.finish().unwrap();

    let checksum = sha256_file(&archive).unwrap();
    let name = ArtifactName::from_archive_path(&archive).unwrap();
    assert!(ripuh::deployment::artifact::inspect_artifact(&archive, &name, &checksum).is_err());
}
