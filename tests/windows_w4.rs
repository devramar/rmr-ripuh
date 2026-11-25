use ripuh::deployment::{ReleaseId, windows_release};
use ripuh::platform::windows::protocol::{self, Operation, Request};
use std::fs;

#[test]
fn marker_switches_between_immutable_directories_and_can_be_cleared() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for release in ["v1", "v2"] {
        let dir = root.join("releases").join(release);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("App.exe"), release).unwrap();
    }
    let v1 = ReleaseId::parse("v1").unwrap();
    let v2 = ReleaseId::parse("v2").unwrap();
    assert_eq!(windows_release::current(root).unwrap(), None);
    windows_release::activate(root, &v1).unwrap();
    let previous = windows_release::installed(root, &v1).unwrap();
    windows_release::activate(root, &v2).unwrap();
    assert_eq!(windows_release::current(root).unwrap(), Some(v2));
    assert_eq!(fs::read(previous.join("App.exe")).unwrap(), b"v1");
    windows_release::activate(root, &v1).unwrap();
    assert_eq!(windows_release::current(root).unwrap(), Some(v1));
    windows_release::clear(root).unwrap();
    assert_eq!(windows_release::current(root).unwrap(), None);
    assert!(!windows_release::marker(root).exists());
    assert!(previous.exists());
}

#[test]
fn invalid_targets_and_case_aliases_cannot_replace_marker() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("releases/v1")).unwrap();
    let v1 = ReleaseId::parse("v1").unwrap();
    windows_release::activate(root, &v1).unwrap();
    for name in ["V1", "missing", "COM1", "foo."] {
        assert!(windows_release::activate(root, &ReleaseId::parse(name).unwrap()).is_err());
    }
    assert_eq!(windows_release::current(root).unwrap(), Some(v1));
    fs::write(windows_release::marker(root), b"../outside\n").unwrap();
    assert!(windows_release::current(root).is_err());
    assert!(windows_release::clear(root).is_err());
}

#[cfg(unix)]
#[test]
fn marker_never_adopts_symlinked_release_or_marker() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("releases")).unwrap();
    fs::create_dir(root.join("outside")).unwrap();
    symlink(root.join("outside"), root.join("releases/v1")).unwrap();
    assert!(windows_release::activate(root, &ReleaseId::parse("v1").unwrap()).is_err());
    fs::write(root.join("outside/id"), "v1").unwrap();
    symlink(root.join("outside/id"), windows_release::marker(root)).unwrap();
    assert!(windows_release::clear(root).is_err());
    assert_eq!(fs::read(root.join("outside/id")).unwrap(), b"v1");
}

#[test]
fn deploy_broker_contract_is_ticketed_not_a_source_path() {
    let operation = Operation::Deploy {
        app: "test-app".into(), artifact: "test-app_v1_windows-x64".into(),
        checksum: "a".repeat(64), ticket: uuid::Uuid::new_v4(),
    };
    let bytes = protocol::encode(&Request::new(operation)).unwrap();
    let decoded = Request::decode(&bytes).unwrap();
    assert_eq!(protocol::encode(&decoded).unwrap(), bytes);
    assert!(Request::decode(br#"{"version":1,"operation":{"kind":"deploy","value":{"app":"test-app","artifact":"test-app_v1_windows-x64","checksum":"abc","ticket":"00000000-0000-0000-0000-000000000000","source":"C:\\private"}}}"#).is_err());
}
