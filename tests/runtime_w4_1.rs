use ripuh::app::{AppName, AppRegistry, RawAppConfig, runtime};
use ripuh::config::RipuhPaths;
use ripuh::deployment::{ReleaseId, ReleaseStore};
use ripuh::platform::HostPlatform;
use std::fs;
use std::path::PathBuf;

#[test]
fn both_layouts_resolve_selected_release_and_preserve_home_during_prune() {
    for platform in [HostPlatform::Linux, HostPlatform::Windows] {
        let temp = tempfile::tempdir().unwrap();
        let paths = RipuhPaths::isolated_for(temp.path(), platform);
        let name = AppName::parse("runtime-probe").unwrap();
        let app = AppRegistry::new(paths.clone())
            .register(RawAppConfig {
                schema: 1,
                name: name.to_string(),
                description: String::new(),
                install_root: paths.apps_root.join(name.as_str()),
                entrypoint: PathBuf::from("Probe.exe"),
                service_user: name.service_user_name(),
                environment_file: paths.env_dir.join("runtime-probe.env"),
                keep_releases: 1,
                health: None,
            })
            .unwrap();
        let old_current = app.install_root.join("current");
        fs::create_dir_all(&old_current).unwrap();
        fs::write(old_current.join(&app.entrypoint), b"unmanaged").unwrap();
        assert!(runtime::resolve(&app).is_err());
        // A home/profile is separate from the installation tree; emulate the profile
        // location on Windows without claiming a real SCM account was provisioned.
        let home = if platform == HostPlatform::Linux {
            paths.linux_homes_root().join(name.as_str())
        } else {
            temp.path().join("Profiles/runtime-probe")
        };
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("state"), b"persistent").unwrap();
        let v1 = ReleaseId::parse("v1").unwrap();
        let v2 = ReleaseId::parse("v2").unwrap();
        for id in [&v1, &v2] {
            let dir = ReleaseStore::release_path(&app, id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(&app.entrypoint), id.as_str()).unwrap();
        }
        ReleaseStore::activate(&app, &v1).unwrap();
        let first = runtime::resolve(&app).unwrap();
        ReleaseStore::activate(&app, &v2).unwrap();
        let second = runtime::resolve(&app).unwrap();
        assert_eq!(fs::read(&first.executable).unwrap(), b"v1");
        assert_eq!(fs::read(&second.executable).unwrap(), b"v2");
        assert_eq!(second.directory, ReleaseStore::release_path(&app, &v2));
        assert_eq!(
            fs::read_to_string(ReleaseStore::current_path(&app)).unwrap(),
            "v2\n"
        );
        ReleaseStore::activate(&app, &v1).unwrap();
        assert_eq!(runtime::resolve(&app).unwrap().directory, first.directory);
        assert_eq!(ReleaseStore::prune(&app, None).unwrap(), vec![v2]);
        assert_eq!(fs::read(home.join("state")).unwrap(), b"persistent");
        fs::remove_file(&first.executable).unwrap();
        assert!(runtime::resolve(&app).is_err());
        ReleaseStore::clear_current(&app).unwrap();
        assert!(runtime::resolve(&app).is_err());
    }
}

#[test]
fn linux_existing_account_with_unrelated_home_is_rejected() {
    use ripuh::app::ServiceUser;
    use ripuh::platform::{UbuntuUserManager, UserManager};
    use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::success(b"999\n".to_vec()),
        CommandOutput::success(b"ripuh-probe:x:999:999::/unrelated:/usr/sbin/nologin\n".to_vec()),
    ]);
    let user = ServiceUser::parse("ripuh-probe").unwrap();
    assert!(
        UbuntuUserManager::new(&runner)
            .ensure_system_user(&user, std::path::Path::new("/var/lib/ripuh/homes/probe"))
            .is_err()
    );
    assert_eq!(runner.calls().len(), 2);
}
