use ripuh::app::{AppName, AppRegistry, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::platform::{HostPlatform, windows};
use std::path::PathBuf;

fn raw(paths: &RipuhPaths, name: &str) -> RawAppConfig {
    let name = AppName::parse(name).unwrap();
    RawAppConfig {
        schema: 1,
        name: name.to_string(),
        description: "W2 fixture".into(),
        install_root: paths.apps_root.join(name.as_str()),
        entrypoint: PathBuf::from("Example.exe"),
        service_user: name.service_user_name(),
        environment_file: paths.env_dir.join(format!("{name}.env")),
        keep_releases: 5,
        health: None,
    }
}

#[test]
fn scm_identity_is_derived_and_status_is_locale_independent() {
    let name = AppName::parse("sportsfix-api").unwrap();
    assert_eq!(windows::service_name(&name), "Ripuh.App.sportsfix-api");
    assert_eq!(
        windows::service_account(&name),
        r"NT SERVICE\Ripuh.App.sportsfix-api"
    );
    let running = windows::map_status(4, true, Some(42), false);
    assert_eq!(running.active_state, "active");
    assert_eq!(running.unit_file_state, "enabled");
    assert_eq!(running.main_pid, Some(42));
    assert_eq!(
        windows::map_status(1, false, None, true).active_state,
        "failed"
    );
    assert_eq!(
        windows::map_status(3, true, None, false).active_state,
        "deactivating"
    );
}

#[test]
fn windows_registry_rejects_aliases_cross_app_paths_and_non_executables() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(temp.path(), HostPlatform::Windows);
    let registry = AppRegistry::new(paths.clone());
    let config = raw(&paths, "demo-app");
    registry.register(config.clone()).unwrap();
    assert_eq!(registry.list().unwrap().len(), 1);
    for entry in [
        "script.cmd",
        "NUL.exe",
        "sub./demo.exe",
        "demo.exe:stream",
        "../demo.exe",
    ] {
        let mut invalid = config.clone();
        invalid.entrypoint = PathBuf::from(entry);
        assert!(registry.validate_raw(invalid).is_err(), "accepted {entry}");
    }
    let mut wrong_root = config.clone();
    wrong_root.install_root = paths.apps_root.join("other-app");
    assert!(registry.validate_raw(wrong_root).is_err());
    let mut wrong_env = config;
    wrong_env.environment_file = paths.env_dir.join("other.env");
    assert!(registry.validate_raw(wrong_env).is_err());
    assert!(registry.validate_raw(raw(&paths, "con")).is_err());
}

#[test]
fn environment_files_are_literal_and_do_not_execute_or_expand() {
    let values =
        windows::parse_environment("\u{feff}# comment\r\nPORT=7248\r\nSECRET=a=b\nVALUE=$HOME\n")
            .unwrap();
    assert_eq!(
        values,
        vec![
            ("PORT".to_owned(), "7248".to_owned()),
            ("SECRET".to_owned(), "a=b".to_owned()),
            ("VALUE".to_owned(), "$HOME".to_owned())
        ]
    );
    assert!(windows::parse_environment("export FOO=bar").is_err());
    assert!(windows::parse_environment("X=a\0b").is_err());
}
