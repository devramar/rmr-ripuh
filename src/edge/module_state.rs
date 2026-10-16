//! Persistent markers for optional host modules.

use crate::config::RipuhPaths;
use crate::error::{io_error, Result, RipuhError};
use crate::util::atomic_file::write_atomic;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleMarker {
    pub schema: u32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutoTlsConfig {
    pub schema: u32,
    pub email: String,
}

pub fn is_installed(paths: &RipuhPaths, name: &str) -> bool {
    paths.module_marker(name).is_file()
}

pub fn require(paths: &RipuhPaths, name: &str) -> Result<()> {
    if is_installed(paths, name) {
        return Ok(());
    }
    Err(RipuhError::Message(format!(
        "optional module '{name}' is not installed; run `sudo ripuh install {name}`"
    )))
}

pub fn write_marker(paths: &RipuhPaths, name: &str) -> Result<()> {
    fs::create_dir_all(&paths.modules_dir)
        .map_err(|error| io_error(&paths.modules_dir, error))?;
    let marker = ModuleMarker {
        schema: 1,
        name: name.to_owned(),
    };
    write_atomic(
        &paths.module_marker(name),
        toml::to_string_pretty(&marker)?.as_bytes(),
        0o644,
    )
}

pub fn write_auto_tls(paths: &RipuhPaths, email: &str) -> Result<()> {
    validate_email(email)?;
    fs::create_dir_all(&paths.modules_dir)
        .map_err(|error| io_error(&paths.modules_dir, error))?;
    let config = AutoTlsConfig {
        schema: 1,
        email: email.to_owned(),
    };
    write_atomic(
        &paths.module_marker("auto-tls"),
        toml::to_string_pretty(&config)?.as_bytes(),
        0o600,
    )
}

pub fn load_auto_tls(paths: &RipuhPaths) -> Result<AutoTlsConfig> {
    let path = paths.module_marker("auto-tls");
    let text = fs::read_to_string(&path).map_err(|error| io_error(&path, error))?;
    let config: AutoTlsConfig = toml::from_str(&text)?;
    if config.schema != 1 {
        return Err(RipuhError::Validation(format!(
            "unsupported auto-tls config schema {}",
            config.schema
        )));
    }
    validate_email(&config.email)?;
    Ok(config)
}

pub fn validate_email(email: &str) -> Result<()> {
    let valid = (3..=254).contains(&email.len())
        && email.is_ascii()
        && email.split_once('@').is_some_and(|(local, domain)| {
            valid_email_local(local)
                && domain.contains('.')
                && domain.split('.').all(valid_dns_label)
        });

    if valid {
        Ok(())
    } else {
        Err(RipuhError::Validation(format!(
            "invalid ACME account email '{email}'"
        )))
    }
}

fn valid_email_local(local: &str) -> bool {
    !local.is_empty()
        && local.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
        })
}

fn valid_dns_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && label.as_bytes()[0].is_ascii_alphanumeric()
        && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}
