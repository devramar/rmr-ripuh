//! Guided bootstrap preflight. OpenSSH owns password/passphrase entry and host trust.
//! No remote changes occur during probing or package inspection.

use super::credentials::verify_admin_key;
use super::model::{HostProfile, ssh_target, validate_ssh_user};
use crate::deploy_keys::normalize_public_key;
use crate::error::{Result, RipuhError, io_error};
use crate::util::command::{CommandRunner, CommandSpec};
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub enum InitialAuth {
    Password,
    Key(PathBuf),
    Agent,
}

/// Direct wizard connections must not silently reuse an existing SSH connection,
/// redirect via a configured alias or accept a changed host key.
pub(super) fn direct_ssh(spec: CommandSpec, first_contact: bool) -> CommandSpec {
    spec.args([
        "-F",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
        "-o",
        if first_contact {
            "StrictHostKeyChecking=ask"
        } else {
            "StrictHostKeyChecking=yes"
        },
        "-o",
        "ControlPath=none",
        "-o",
        "ForwardAgent=no",
        "-o",
        "ConnectTimeout=10",
    ])
}

fn initial_spec(
    profile: &HostProfile,
    user: &str,
    auth: &InitialAuth,
    first: bool,
    tty: bool,
) -> Result<CommandSpec> {
    profile.validate()?;
    validate_ssh_user(user)?;
    let mut spec = direct_ssh(CommandSpec::new("ssh"), first)
        .args(["-o", "BatchMode=no", if tty { "-tt" } else { "-T" }, "-p"])
        .arg(profile.port.to_string());
    spec = match auth {
        InitialAuth::Password => spec.args([
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "PreferredAuthentications=password,keyboard-interactive",
        ]),
        InitialAuth::Key(key) => {
            verify_admin_key(key)?;
            spec.arg("-i").arg(key.as_os_str()).args([
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "PreferredAuthentications=publickey",
                "-o",
                "PasswordAuthentication=no",
                "-o",
                "KbdInteractiveAuthentication=no",
            ])
        }
        InitialAuth::Agent => spec.args([
            "-o",
            "IdentityFile=none",
            "-o",
            "PreferredAuthentications=publickey",
            "-o",
            "PasswordAuthentication=no",
            "-o",
            "KbdInteractiveAuthentication=no",
        ]),
    };
    Ok(spec.arg(ssh_target(user, &profile.host)))
}

/// Probe only the currently supported remote installer target (Ubuntu Linux).
/// Other platforms are rejected before key authorisation or installation.
pub fn probe_bootstrap<R: CommandRunner>(
    runner: &R,
    profile: &HostProfile,
    user: &str,
    auth: &InitialAuth,
) -> Result<String> {
    let spec = initial_spec(profile, user, auth, true, false)?
        .arg("uname -sm; . /etc/os-release && printf '%s\\n' \"$ID\"");
    let output = runner.run(&spec)?;
    super::manager::reject_ssh_transport_failure(&output)?;
    let output = output.ensure_success(&spec)?.stdout_string();
    let mut lines = output.lines();
    let machine = lines.next().unwrap_or_default();
    let distribution = lines.next().unwrap_or_default();
    match (machine, distribution) {
        ("Linux x86_64", "ubuntu") => Ok("linux-x64".to_owned()),
        ("Linux aarch64", "ubuntu") => Ok("linux-arm64".to_owned()),
        _ => Err(RipuhError::UnsupportedPlatform(format!(
            "guided bootstrap currently supports Ubuntu Linux x64/arm64; remote probe: {output}"
        ))),
    }
}

/// Append only a validated public key, without replacing existing authorisations.
/// Exact repeat attempts are idempotent. The private key is never transmitted.
pub fn authorise_admin_key<R: CommandRunner>(
    runner: &R,
    profile: &HostProfile,
    user: &str,
    auth: &InitialAuth,
    public: &Path,
) -> Result<()> {
    let bytes = fs::read(public).map_err(|error| io_error(public, error))?;
    let key = normalize_public_key(&bytes)?;
    let quoted = format!("'{}'", key.replace('\'', "'\"'\"'"));
    let command = format!(
        "set -eu; umask 077; mkdir -p \"$HOME/.ssh\"; chmod 700 \"$HOME/.ssh\"; touch \"$HOME/.ssh/authorized_keys\"; chmod 600 \"$HOME/.ssh/authorized_keys\"; if ! grep -Fqx -- {quoted} \"$HOME/.ssh/authorized_keys\"; then printf '\\n%s\\n' {quoted} >> \"$HOME/.ssh/authorized_keys\"; fi"
    );
    let spec = initial_spec(profile, user, auth, false, false)?.arg(command);
    let output = runner.run(&spec)?;
    super::manager::reject_ssh_transport_failure(&output)?;
    output.ensure_success(&spec)?;
    Ok(())
}

pub fn verify_bootstrap_key<R: CommandRunner>(
    runner: &R,
    profile: &HostProfile,
    user: &str,
    private: &Path,
) -> Result<()> {
    let spec = initial_spec(
        profile,
        user,
        &InitialAuth::Key(private.to_owned()),
        false,
        false,
    )?
    .arg("true");
    let output = runner.run(&spec)?;
    super::manager::reject_ssh_transport_failure(&output)?;
    output.ensure_success(&spec)?;
    Ok(())
}

/// Check sudo separately before sending/installing the distribution. A successful
/// sudo validation is not a guarantee that every installer operation is authorised.
pub fn verify_bootstrap_sudo<R: CommandRunner>(
    runner: &R,
    profile: &HostProfile,
    user: &str,
    private: &Path,
) -> Result<()> {
    let spec = initial_spec(
        profile,
        user,
        &InitialAuth::Key(private.to_owned()),
        false,
        true,
    )?
    .arg("sudo -v");
    let output = runner.run_passthrough(&spec)?;
    if !output.is_success() {
        return Err(RipuhError::Message(
            "administrator sudo validation failed (see SSH/sudo output)".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct PackageManifest {
    schema: u32,
    name: String,
    version: String,
    runtime: String,
}

/// Check the trusted local distribution's manifest and checksum before mutating
/// the host. The existing installer repeats the checksum check at transfer time.
pub fn inspect_bootstrap_package(path: &Path, runtime: &str) -> Result<String> {
    let file = File::open(path).map_err(|error| io_error(path, error))?;
    let mut archive = tar::Archive::new(GzDecoder::new(file));
    let mut manifest = None;
    let mut required = [false; 4];
    let mut root = None;
    let mut seen = BTreeSet::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let entry_path = entry.path()?.into_owned();
        let mut parts = entry_path.components();
        let Some(std::path::Component::Normal(directory)) = parts.next() else {
            return Err(RipuhError::Validation(
                "invalid server package path".to_owned(),
            ));
        };
        if root
            .get_or_insert_with(|| directory.to_os_string())
            .as_os_str()
            != directory
            || !seen.insert(entry_path.clone())
        {
            return Err(RipuhError::Validation(
                "multiple server package roots or duplicate members".to_owned(),
            ));
        }
        let Some(std::path::Component::Normal(name)) = parts.next() else {
            if entry.header().entry_type().is_dir() && entry_path.components().count() == 1 {
                continue;
            }
            return Err(RipuhError::Validation(
                "server package must have one enclosing directory".to_owned(),
            ));
        };
        if parts.next().is_some() || !entry.header().entry_type().is_file() {
            return Err(RipuhError::Validation(
                "unexpected server package member".to_owned(),
            ));
        }
        match name.to_str() {
            Some("manifest.json") => {
                if manifest.is_some() || entry.size() > 65536 {
                    return Err(RipuhError::Validation(
                        "invalid server package manifest".to_owned(),
                    ));
                }
                let mut data = String::new();
                entry.read_to_string(&mut data)?;
                manifest = Some(serde_json::from_str::<PackageManifest>(&data).map_err(
                    |error| {
                        RipuhError::Validation(format!("invalid server package manifest: {error}"))
                    },
                )?);
            }
            Some("INSTALL") => required[0] = true,
            Some("ripuh") => required[1] = true,
            Some("ripuh-host") => required[2] = true,
            Some("ripuh-priv") => required[3] = true,
            _ => {}
        }
    }
    let manifest = manifest
        .ok_or_else(|| RipuhError::Validation("server package manifest missing".to_owned()))?;
    if manifest.schema != 1
        || manifest.name != "ripuh"
        || manifest.runtime != runtime
        || manifest.version.is_empty()
        || !required.into_iter().all(|value| value)
    {
        return Err(RipuhError::Validation(format!(
            "expected a complete RIPUH {runtime} server distribution; found {} {} {}",
            manifest.name, manifest.version, manifest.runtime
        )));
    }
    let digest = super::manager::sha256_file(path)?;
    let mut sidecar = path.as_os_str().to_owned();
    sidecar.push(".sha256");
    let sidecar = PathBuf::from(sidecar);
    if sidecar.is_file() && crate::deployment::read_checksum_file(&sidecar)? != digest {
        return Err(RipuhError::Validation(
            "server package checksum mismatch".to_owned(),
        ));
    }
    Ok(manifest.version)
}
