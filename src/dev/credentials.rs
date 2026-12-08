//! Administrator key generation and local reference validation. No private key
//! bytes or passphrases are read, copied into configuration, or sent to a host.

use super::model::HostProfileName;
use super::paths::{secure_dir, secure_file};
use crate::error::{Result, RipuhError, io_error};
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::{Path, PathBuf};

pub fn default_ssh_directory() -> Result<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .map(|home| home.join(".ssh"))
        .ok_or_else(|| RipuhError::Message(format!("{variable} is not set; specify --directory")))
}

pub(super) fn verify_admin_key(path: &Path) -> Result<()> {
    let metadata = fs::metadata(path).map_err(|error| io_error(path, error))?;
    if !metadata.is_file() {
        return Err(RipuhError::Validation(
            "administrator key must be a regular file".to_owned(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(RipuhError::Validation(format!(
                "administrator private key {} must not be accessible to group or other users",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Generate into a private staging directory and publish without replacing any
/// existing file, even if another invocation creates the destination meanwhile.
/// OpenSSH owns interactive passphrase entry; no passphrase is passed in argv.
pub fn create_admin_keypair<R: CommandRunner>(
    runner: &R,
    name: &str,
    directory: &Path,
    no_passphrase: bool,
) -> Result<(PathBuf, PathBuf)> {
    HostProfileName::parse(name.to_owned())?;
    if !directory.exists() {
        // Do not chmod an existing user-selected directory.
        secure_dir(directory)?;
    }
    let directory = directory
        .canonicalize()
        .map_err(|error| io_error(directory, error))?;
    let private = directory.join(name);
    let public = directory.join(format!("{name}.pub"));
    for path in [&private, &public] {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                return Err(RipuhError::Message(format!(
                    "credential destination already exists: {}",
                    path.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(path, error)),
        }
    }
    let staging = directory.join(format!(".ripuh-keygen-{}", uuid::Uuid::new_v4()));
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder
        .create(&staging)
        .map_err(|error| io_error(&staging, error))?;
    let result = (|| -> Result<()> {
        secure_dir(&staging)?;
        let staged_private = staging.join("key");
        let staged_public = staging.join("key.pub");
        let mut spec = CommandSpec::new("ssh-keygen")
            .args(["-t", "ed25519", "-C", name, "-f"])
            .arg(staged_private.as_os_str());
        if no_passphrase {
            spec = spec.args(["-N", ""]);
        }
        runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        secure_file(&staged_private)?;
        verify_admin_key(&staged_private)?;
        if !staged_public.is_file() {
            return Err(RipuhError::Message(
                "ssh-keygen did not create a public key".to_owned(),
            ));
        }
        // Hard links are atomic no-clobber publications on the same filesystem.
        fs::hard_link(&staged_public, &public).map_err(|error| io_error(&public, error))?;
        if let Err(error) = fs::hard_link(&staged_private, &private) {
            fs::remove_file(&public).map_err(|cleanup| io_error(&public, cleanup))?;
            return Err(io_error(&private, error));
        }
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(&staging).map_err(|error| io_error(&staging, error));
    result?;
    cleanup?;
    Ok((private, public))
}
