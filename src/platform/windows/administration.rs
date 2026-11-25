//! Windows administration used by the W3 broker and elevated installer/uninstaller.
//! Registration uses only fixed per-app paths.
//! The service account never receives write access to registry/config or executable files.

use super::{scm::WindowsServiceManager, service_account};
use crate::app::{AppName, AppRegistry, RawAppConfig};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::platform::ServiceManager;
use crate::util::command::{CommandRunner, CommandSpec};
use crate::util::lock::FileLock;
use std::{fs, path::Path};
use std::os::windows::fs::MetadataExt;

pub fn ensure_administrator<R: CommandRunner>(runner: &R) -> Result<()> {
    let spec = CommandSpec::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "$p=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()); if ($p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { exit 0 }; exit 1"]);
    if !runner.run(&spec)?.is_success() {
        return Err(RipuhError::Privilege("open an elevated Administrator terminal for Windows W2 mutations".into()));
    }
    Ok(())
}

/// Reject reparse points rather than following them during privileged provisioning.
pub fn ordinary_path(path: &Path) -> Result<()> {
    for ancestor in path.ancestors() {
        if !ancestor.has_root() { continue; }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                return Err(RipuhError::Validation(format!("reparse point is not allowed in W2: {}", ancestor.display())));
            }
            Ok(_) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(io_error(ancestor, error)),
        }
    }
    Ok(())
}

fn protect<R: CommandRunner>(runner: &R, path: &Path, account: &str, directory: bool) -> Result<()> {
    ordinary_path(path)?;
    // These are newly created objects. Removing inherited ACEs leaves no inherited Users RX.
    let inherit = if directory { "(OI)(CI)" } else { "" };
    let spec = CommandSpec::new(r"C:\Windows\System32\icacls.exe").arg(path.as_os_str())
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("*S-1-5-18:{inherit}F"))
        .arg(format!("*S-1-5-32-544:{inherit}F"))
        .arg(format!("{account}:{inherit}RX"));
    runner.run(&spec)?.ensure_success(&spec)?;
    Ok(())
}

pub fn register<R: CommandRunner>(runner: &R, paths: &RipuhPaths, raw: RawAppConfig) -> Result<()> {
    ensure_administrator(runner)?;
    ordinary_path(&paths.locks_dir)?;
    let _lock = FileLock::acquire(paths.locks_dir.join("windows-apps.lock"))?;
    let registry = AppRegistry::new(paths.clone());
    let app = registry.validate_raw(raw.clone())?;
    for path in [&app.install_root, &app.environment_file, &registry.config_path(&app.name)] {
        ordinary_path(path)?;
        if path.exists() {
            return Err(RipuhError::Validation(format!("W2 registration requires a fresh destination: {}", path.display())));
        }
    }
    let scm = WindowsServiceManager::new(paths);
    scm.create(&app)?;
    let mut registered = false;
    let result = (|| -> Result<()> {
        fs::create_dir(&app.install_root).map_err(|e| io_error(&app.install_root, e))?;
        let account = service_account(&app.name);
        protect(runner, &app.install_root, &account, true)?;
        fs::create_dir(app.working_directory())?;
        // Empty environment file only; the administrator populates it in place later.
        fs::OpenOptions::new().write(true).create_new(true).open(&app.environment_file)?;
        protect(runner, &app.environment_file, &account, false)?;
        registry.register(raw)?;
        registered = true;
        // Do not start yet: an admin must manually stage the executable in current/.
        scm.enable(&app)?;
        Ok(())
    })();
    if let Err(error) = result {
        if let Err(cleanup) = scm.remove(&app) {
            return Err(RipuhError::Message(format!("registration failed: {error}; SCM cleanup failed: {cleanup}")));
        }
        if registered { registry.remove_registration(&app.name)?; }
        // Leave filesystem residue for an administrator to inspect; never recursively delete
        // files potentially added concurrently by an operator.
        return Err(error);
    }
    Ok(())
}

pub fn remove<R: CommandRunner>(runner: &R, paths: &RipuhPaths, name: &AppName) -> Result<()> {
    ensure_administrator(runner)?;
    ordinary_path(&paths.locks_dir)?;
    let _lock = FileLock::acquire(paths.locks_dir.join("windows-apps.lock"))?;
    let registry = AppRegistry::new(paths.clone());
    ordinary_path(&registry.config_path(name))?;
    let app = registry.load(name)?;
    WindowsServiceManager::new(paths).remove(&app)?;
    registry.remove_registration(name)
}
