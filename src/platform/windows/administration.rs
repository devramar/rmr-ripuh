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
        return Err(RipuhError::Privilege("open an elevated Administrator terminal for Windows mutations".into()));
    }
    Ok(())
}

/// Reject reparse points rather than following them during privileged provisioning.
pub fn ordinary_path(path: &Path) -> Result<()> {
    for ancestor in path.ancestors() {
        if !ancestor.has_root() { continue; }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                return Err(RipuhError::Validation(format!("reparse point is not allowed: {}", ancestor.display())));
            }
            Ok(_) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(io_error(ancestor, error)),
        }
    }
    Ok(())
}

/// Only walk immutable/admin-owned trees. Never walk service-writable data directories.
pub fn ordinary_tree(path: &Path) -> Result<()> {
    ordinary_path(path)?;
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(RipuhError::Validation(format!("reparse point is not allowed: {}", path.display())));
        }
        if meta.is_dir() {
            for entry in fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
        }
    }
    Ok(())
}

fn acl_script(path: &Path, account: &str, directory: bool, writable: bool, apply: bool) -> CommandSpec {
    let path = path.to_string_lossy().replace('\'', "''");
    let account = account.replace('\'', "''");
    let flags = if directory { "OICI" } else { "" };
    let mask = if writable { "0x1301bf" } else { "0x1200a9" };
    let kind = if directory { "DirectorySecurity" } else { "FileSecurity" };
    // Compare the canonical DACL as a set of raw ACEs, not localized account names.
    // Verify ownership too: an untrusted owner could rewrite an otherwise restrictive DACL.
    let script = format!(
        "$ErrorActionPreference='Stop'; $p='{path}'; \
         $sid=([System.Security.Principal.NTAccount]::new('{account}')).Translate([System.Security.Principal.SecurityIdentifier]).Value; \
         $sddl=\"O:BAG:BAD:P(A;{flags};FA;;;SY)(A;{flags};FA;;;BA)(A;{flags};{mask};;;$sid)\"; \
         $expected=[System.Security.AccessControl.{kind}]::new(); $expected.SetSecurityDescriptorSddlForm($sddl); \
         if (${apply}) {{ Set-Acl -LiteralPath $p -AclObject $expected }}; \
         $actual=Get-Acl -LiteralPath $p; \
         $owner=$actual.GetOwner([System.Security.Principal.SecurityIdentifier]).Value; \
         if (!$actual.AreAccessRulesProtected -or $owner -notin @('S-1-5-18','S-1-5-32-544')) {{ throw 'unsafe owner or inherited ACL' }}; \
         $rules={{ param($acl) $acl.GetAccessRules($true,$true,[System.Security.Principal.SecurityIdentifier]) | ForEach-Object {{ \
         \"$($_.IdentityReference.Value):$([int]$_.FileSystemRights):$([int]$_.InheritanceFlags):$([int]$_.PropagationFlags):$([int]$_.AccessControlType):$($_.IsInherited)\" }} | Sort-Object }}; \
         if (Compare-Object -ReferenceObject @(& $rules $expected) -DifferenceObject @(& $rules $actual)) {{ throw 'unexpected RIPUH ACL' }}"
    );
    CommandSpec::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"]).arg(script)
}

fn protect<R: CommandRunner>(runner: &R, path: &Path, account: &str, directory: bool, writable: bool) -> Result<()> {
    ordinary_path(path)?;
    let spec = acl_script(path, account, directory, writable, true);
    runner.run(&spec)?.ensure_success(&spec)?;
    Ok(())
}

fn verify<R: CommandRunner>(runner: &R, path: &Path, account: &str, directory: bool, writable: bool) -> Result<()> {
    ordinary_path(path)?;
    let metadata = fs::symlink_metadata(path)?;
    if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
        return Err(RipuhError::Validation(format!("unexpected filesystem object: {}", path.display())));
    }
    let spec = acl_script(path, account, directory, writable, false);
    runner.run(&spec)?.ensure_success(&spec)?;
    Ok(())
}

/// W2's manually staged directory is not an immutable release. Refuse to silently
/// convert a nonempty directory; the operator must stop and archive it first.
pub fn prepare_release_layout<R: CommandRunner>(runner: &R, app: &crate::app::AppConfig) -> Result<()> {
    let account = service_account(&app.name);
    let legacy = app.working_directory();
    ordinary_path(&legacy)?;
    if legacy.exists() && fs::read_dir(&legacy)?.next().is_some() {
        return Err(RipuhError::Validation("archive the W2 current directory before using managed releases".into()));
    }
    verify(runner, &app.install_root, &account, true, false)?;
    verify(runner, &app.environment_file, &account, false, false)?;
    for (path, writable) in [(app.install_root.join("releases"), false), (app.install_root.join("data"), true)] {
        ordinary_path(&path)?;
        if path.exists() {
            verify(runner, &path, &account, true, writable)?;
        } else {
            fs::create_dir(&path).map_err(|e| io_error(&path, e))?;
            protect(runner, &path, &account, true, writable)?;
        }
    }
    Ok(())
}

/// Read-only doctor check; do not auto-migrate old W2 installations.
pub fn verify_release_layout<R: CommandRunner>(runner: &R, app: &crate::app::AppConfig) -> Result<()> {
    let account = service_account(&app.name);
    verify(runner, &app.install_root, &account, true, false)?;
    verify(runner, &app.environment_file, &account, false, false)?;
    verify(runner, &app.install_root.join("releases"), &account, true, false)?;
    verify(runner, &app.install_root.join("data"), &account, true, true)?;
    crate::deployment::ReleaseStore::current_release(app)?;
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
        protect(runner, &app.install_root, &account, true, false)?;
        // Empty environment file only; the administrator populates it in place later.
        fs::OpenOptions::new().write(true).create_new(true).open(&app.environment_file)?;
        protect(runner, &app.environment_file, &account, false, false)?;
        prepare_release_layout(runner, &app)?;
        registry.register(raw)?;
        registered = true;
        // Do not start yet: the operator must deploy the initial immutable release.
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
