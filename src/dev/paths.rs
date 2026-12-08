//! Workstation-local RIPUH paths and private-key permission checks.

use super::model::HostProfileName;
use crate::deploy_keys::DeployIdentityName;
use crate::error::{Result, RipuhError, io_error};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevPaths {
    pub root: PathBuf,
    pub hosts_dir: PathBuf,
    pub keys_dir: PathBuf,
}

impl DevPaths {
    pub fn production() -> Result<Self> {
        Ok(Self::from_root(default_config_root()?))
    }

    pub fn isolated(root: impl AsRef<Path>) -> Self {
        Self::from_root(root.as_ref().to_path_buf())
    }

    fn from_root(root: PathBuf) -> Self {
        Self {
            hosts_dir: root.join("hosts"),
            keys_dir: root.join("keys"),
            root,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        secure_dir(&self.root)?;
        secure_dir(&self.hosts_dir)?;
        secure_dir(&self.keys_dir)
    }

    pub fn host_file(&self, name: &HostProfileName) -> PathBuf {
        self.hosts_dir.join(format!("{}.toml", name.as_str()))
    }

    pub fn host_keys_dir(&self, name: &HostProfileName) -> PathBuf {
        self.keys_dir.join(name.as_str())
    }

    pub fn private_key(&self, host: &HostProfileName, identity: &DeployIdentityName) -> PathBuf {
        self.host_keys_dir(host).join(identity.as_str())
    }

    pub fn public_key(&self, host: &HostProfileName, identity: &DeployIdentityName) -> PathBuf {
        self.host_keys_dir(host)
            .join(format!("{}.pub", identity.as_str()))
    }
}

#[cfg(windows)]
fn default_config_root() -> Result<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("ripuh"))
        .ok_or_else(|| {
            RipuhError::Message(
                "APPDATA is not set; cannot determine ripuhdev configuration directory".to_owned(),
            )
        })
}

#[cfg(not(windows))]
fn default_config_root() -> Result<PathBuf> {
    if let Some(value) = std::env::var_os("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(value).join("ripuh"));
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join(".config/ripuh"))
        .ok_or_else(|| {
            RipuhError::Message(
                "HOME is not set; cannot determine ripuhdev configuration directory".to_owned(),
            )
        })
}

pub fn secure_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| io_error(path, e))?;
    set_mode(path, 0o700)
}

pub fn secure_file(path: &Path) -> Result<()> {
    set_mode(path, 0o600)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| io_error(path, error))
}

#[cfg(windows)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    // Restrict RIPUH-owned paths to the current user and privileged OS accounts.
    // Pass the literal path through the environment, never through script interpolation.
    let kind = if mode == 0o700 {
        "DirectorySecurity"
    } else {
        "FileSecurity"
    };
    let flags = if mode == 0o700 { "OICI" } else { "" };
    let script = format!(
        "$ErrorActionPreference='Stop'; $p=$env:RIPUH_ACL_PATH; \
         $item=Get-Item -LiteralPath $p -Force; \
         if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {{ throw 'reparse point not allowed' }}; \
         $sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value; \
         $acl=[Security.AccessControl.{kind}]::new(); \
         $acl.SetSecurityDescriptorSddlForm(\"D:P(A;{flags};FA;;;SY)(A;{flags};FA;;;BA)(A;{flags};FA;;;$sid)\"); \
         Set-Acl -LiteralPath $p -AclObject $acl; \
         if (!(Get-Acl -LiteralPath $p).AreAccessRulesProtected) {{ throw 'ACL inheritance not disabled' }}"
    );
    let output =
        std::process::Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .env("RIPUH_ACL_PATH", path)
            .output()?;
    if !output.status.success() {
        return Err(RipuhError::Message(format!(
            "could not protect {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

pub fn verify_private_key_permissions(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(RipuhError::Message(format!(
            "deployment private key is missing: {}",
            path.display()
        )));
    }
    verify_platform_private_key_permissions(path)
}

#[cfg(unix)]
fn verify_platform_private_key_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path)
        .map_err(|error| io_error(path, error))?
        .permissions()
        .mode()
        & 0o777;
    if mode & 0o077 != 0 {
        return Err(RipuhError::Validation(format!(
            "deployment private key {} is accessible by group/other users (mode {:o}); expected 0600",
            path.display(),
            mode
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn verify_platform_private_key_permissions(_path: &Path) -> Result<()> {
    Ok(())
}
