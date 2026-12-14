//! Locate a local executable for workstation/tool integration, without shell execution.

use std::env;
use std::path::{Path, PathBuf};

pub fn find_on_path(program: &str) -> Option<PathBuf> {
    if program.contains(std::path::MAIN_SEPARATOR) {
        let path = PathBuf::from(program);
        return is_executable(&path).then_some(path);
    }

    if let Some(path) = env::var_os("PATH") {
        if let Some(found) = env::split_paths(&path)
            .map(|dir| dir.join(program))
            .find(|candidate| is_executable(candidate))
        {
            return Some(found);
        }
    }

    // Administrative binaries such as sshd, visudo and useradd are commonly under
    // sbin directories that are absent from an unprivileged operator's PATH. Doctor
    // should test host capability rather than accidentally testing shell profile policy.
    #[cfg(unix)]
    for dir in ["/usr/local/sbin", "/usr/sbin", "/sbin"] {
        let candidate = Path::new(dir).join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }

    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
