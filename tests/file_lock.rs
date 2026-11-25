use ripuh::util::lock::FileLock;
use std::fs;
use tempfile::tempdir;

#[test]
fn file_lock_preserves_contents_and_releases_on_drop() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("deployment.lock");
    fs::write(&path, b"existing lock metadata").unwrap();

    let lock = FileLock::acquire(&path).unwrap();
    assert!(FileLock::acquire(&path).is_err());

    drop(lock);
    assert_eq!(fs::read(&path).unwrap(), b"existing lock metadata");

    let lock = FileLock::acquire(&path).unwrap();
    drop(lock);
    assert_eq!(fs::read(&path).unwrap(), b"existing lock metadata");
}
