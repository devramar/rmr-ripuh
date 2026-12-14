//! Validated application identity and configuration types.
//!
//! Raw TOML is converted into these domain types before it can influence users, paths,
//! systemd units, environment policy, or release retention.

use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AppName(String);

impl AppName {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let bytes = value.as_bytes();
        let valid = (2..=48).contains(&bytes.len())
            && bytes[0].is_ascii_lowercase()
            && bytes
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
        if !valid {
            return Err(RipuhError::Validation(format!(
                "application name '{value}' must match ^[a-z][a-z0-9-]{{1,47}}$"
            )));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Reserve command namespaces for new applications without making existing
    /// registry entries unreadable. Explicit native application addressing can
    /// still operate on a pre-existing application with a reserved name.
    pub fn validate_cli_scope(&self) -> Result<()> {
        if matches!(
            self.as_str(),
            "version"
                | "install"
                | "uninstall"
                | "doctor"
                | "list"
                | "add"
                | "remove"
                | "template"
                | "preflight"
                | "configure"
                | "hooks"
                | "deploy-keys"
                | "updater"
                | "edge"
                | "help"
                | "service"
                | "application"
                | "ssh"
                | "status"
                | "credentials"
                | "identity"
        ) {
            return Err(RipuhError::Validation(format!(
                "'{self}' is a reserved server CLI command name"
            )));
        }
        Ok(())
    }

    pub fn service_name(&self) -> String {
        format!("ripuh-{}.service", self.0)
    }

    /// Linux account names are kept <= 32 bytes. Short app names use the readable
    /// `ripuh-<app>` form; longer names retain a readable prefix plus a stable FNV-1a
    /// suffix. This is identity derivation, not a security hash.
    pub fn service_user_name(&self) -> String {
        let direct = format!("ripuh-{}", self.0);
        if direct.len() <= 32 {
            return direct;
        }

        let hash = fnv1a32(self.0.as_bytes());
        let prefix_len = 17usize.min(self.0.len());
        format!("ripuh-{}-{hash:08x}", &self.0[..prefix_len])
    }
}

impl fmt::Display for AppName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for AppName {
    type Err = RipuhError;
    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceUser(String);

impl ServiceUser {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let bytes = value.as_bytes();
        let valid = value.starts_with("ripuh-")
            && bytes.len() <= 32
            && bytes
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-');
        if !valid {
            return Err(RipuhError::Validation(format!(
                "service user '{value}' must begin with 'ripuh-', be <= 32 chars, and use \
                 lowercase letters, digits, '_' or '-'"
            )));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HealthConfig {
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(default = "default_health_timeout")]
    pub timeout_seconds: u32,
    #[serde(default = "default_health_attempts")]
    pub attempts: u32,
    #[serde(default = "default_health_delay")]
    pub delay_seconds: u32,
}

fn default_health_timeout() -> u32 {
    5
}
fn default_health_attempts() -> u32 {
    10
}
fn default_health_delay() -> u32 {
    2
}
fn default_schema() -> u32 {
    1
}
fn default_keep_releases() -> u32 {
    5
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RawAppConfig {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub install_root: PathBuf,
    pub entrypoint: PathBuf,
    pub service_user: String,
    pub environment_file: PathBuf,
    #[serde(default = "default_keep_releases")]
    pub keep_releases: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<HealthConfig>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistrationWithEnvironment {
    pub config: RawAppConfig,
    pub environment: String,
}

// Systemd applies EnvironmentFile to privileged execution callbacks too. Keep
// native result variables authoritative and strip loader/code-injection options
// from the service environment. Apps needing those options can set them in their
// own unprivileged entrypoint. The environment file remains administrator-owned.
pub(crate) const CALLBACK_UNSET_ENV: &[&str] = &[
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "LD_AUDIT",
    "LD_DEBUG",
    "LD_DEBUG_OUTPUT",
    "LD_PROFILE",
    "LD_PROFILE_OUTPUT",
    "LD_ORIGIN_PATH",
    "LD_TRACE_LOADED_OBJECTS",
    "LD_SHOW_AUXV",
    "LD_BIND_NOT",
    "LD_BIND_NOW",
    "LD_DYNAMIC_WEAK",
    "LD_HWCAP_MASK",
    "LD_USE_LOAD_BIAS",
    "LD_VERBOSE",
    "LD_WARN",
    "LD_ASSUME_KERNEL",
    "LD_PREFER_MAP_32BIT_EXEC",
    "GLIBC_TUNABLES",
    "GCONV_PATH",
    "LOCPATH",
    "NLSPATH",
    "MALLOC_TRACE",
];

/// Validate the portable single-line subset of native environment file syntax.
/// Diagnostics never contain environment values.
pub fn validate_environment_input(text: &str) -> Result<()> {
    if text.len() > 1024 * 1024 {
        return Err(RipuhError::Validation("environment exceeds 1 MiB".into()));
    }
    let mut keys = std::collections::HashSet::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.chars().any(|ch| ch.is_control() && ch != '\t') || line.ends_with('\\') {
            return Err(RipuhError::Validation(format!(
                "invalid control character or continuation in environment line {}",
                index + 1
            )));
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (key, _) = line.split_once('=').ok_or_else(|| {
            RipuhError::Validation(format!(
                "expected KEY=VALUE in environment line {}",
                index + 1
            ))
        })?;
        if key.is_empty()
            || !key
                .bytes()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
            || !key
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
            || !keys.insert(key)
        {
            return Err(RipuhError::Validation(format!(
                "invalid or duplicate environment key at line {}",
                index + 1
            )));
        }
        if key.starts_with("LD_")
            || CALLBACK_UNSET_ENV.contains(&key)
            || matches!(
                key,
                "INVOCATION_ID" | "SERVICE_RESULT" | "EXIT_CODE" | "EXIT_STATUS"
            )
        {
            return Err(RipuhError::Validation(format!(
                "reserved execution environment key at line {}; set app-specific loader options in the unprivileged entrypoint",
                index + 1
            )));
        }
    }
    Ok(())
}

impl RawAppConfig {
    pub fn reject_retired_health(&self) -> Result<()> {
        if self.health.is_some() {
            return Err(RipuhError::Validation("[health] has been retired; remove the section (application monitoring is operator-owned)".into()));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppConfig {
    pub schema: u32,
    pub name: AppName,
    pub description: String,
    pub install_root: PathBuf,
    pub entrypoint: PathBuf,
    pub service_user: ServiceUser,
    pub environment_file: PathBuf,
    pub keep_releases: u32,
    pub health: Option<HealthConfig>,
}

impl AppConfig {
    pub fn service_name(&self) -> String {
        self.name.service_name()
    }

    pub fn to_raw(&self) -> RawAppConfig {
        RawAppConfig {
            schema: self.schema,
            name: self.name.to_string(),
            description: self.description.clone(),
            install_root: self.install_root.clone(),
            entrypoint: self.entrypoint.clone(),
            service_user: self.service_user.as_str().to_owned(),
            environment_file: self.environment_file.clone(),
            keep_releases: self.keep_releases,
            health: self.health.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ValidationPolicy {
    pub allowed_app_roots: Vec<PathBuf>,
    pub allowed_env_roots: Vec<PathBuf>,
}

impl ValidationPolicy {
    pub fn production(paths: &RipuhPaths) -> Self {
        Self {
            allowed_app_roots: vec![paths.apps_root.clone()],
            allowed_env_roots: vec![paths.env_dir.clone()],
        }
    }

    pub fn validate(&self, raw: RawAppConfig) -> Result<AppConfig> {
        let mut errors = Vec::new();

        if raw.schema != 1 {
            errors.push(format!("unsupported schema {}; expected 1", raw.schema));
        }

        let name = match AppName::parse(raw.name.clone()) {
            Ok(v) => Some(v),
            Err(e) => {
                errors.push(e.to_string());
                None
            }
        };

        let service_user = match ServiceUser::parse(raw.service_user.clone()) {
            Ok(v) => Some(v),
            Err(e) => {
                errors.push(e.to_string());
                None
            }
        };

        if let (Some(name), Some(service_user)) = (&name, &service_user) {
            let expected = name.service_user_name();
            if service_user.as_str() != expected {
                errors.push(format!(
                    "service_user '{}' is not the derived identity for '{}'; expected '{}'",
                    service_user.as_str(),
                    name,
                    expected
                ));
            }
        }

        validate_single_line("description", &raw.description, &mut errors);
        validate_absolute_safe_path("install_root", &raw.install_root, &mut errors);
        validate_relative_safe_path("entrypoint", &raw.entrypoint, &mut errors);
        validate_absolute_safe_path("environment_file", &raw.environment_file, &mut errors);

        if !under_any_root(&raw.install_root, &self.allowed_app_roots) {
            errors.push(format!(
                "install_root '{}' is not beneath an allowed application root",
                raw.install_root.display()
            ));
        }
        if !under_any_root(&raw.environment_file, &self.allowed_env_roots) {
            errors.push(format!(
                "environment_file '{}' is not beneath an allowed environment root",
                raw.environment_file.display()
            ));
        }
        if !(1..=100).contains(&raw.keep_releases) {
            errors.push("keep_releases must be between 1 and 100".to_owned());
        }

        if let Some(health) = &raw.health {
            validate_health(health, &mut errors);
        }

        if !errors.is_empty() {
            return Err(RipuhError::Validation(
                errors
                    .into_iter()
                    .map(|e| format!("- {e}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }

        let name = name.ok_or_else(|| {
            RipuhError::Message("application validation lost the parsed app name".to_owned())
        })?;
        let service_user = service_user.ok_or_else(|| {
            RipuhError::Message("application validation lost the parsed service user".to_owned())
        })?;

        Ok(AppConfig {
            schema: raw.schema,
            name,
            description: raw.description,
            install_root: raw.install_root,
            entrypoint: raw.entrypoint,
            service_user,
            environment_file: raw.environment_file,
            keep_releases: raw.keep_releases,
            health: raw.health,
        })
    }
}

fn validate_single_line(field: &str, value: &str, errors: &mut Vec<String>) {
    if value.chars().any(|c| c.is_control()) {
        errors.push(format!("{field} must not contain control characters"));
    }
}

fn validate_absolute_safe_path(field: &str, path: &Path, errors: &mut Vec<String>) {
    if !path.is_absolute() {
        errors.push(format!("{field} must be absolute: '{}'", path.display()));
        return;
    }
    validate_path_components(field, path, errors);
}

fn validate_relative_safe_path(field: &str, path: &Path, errors: &mut Vec<String>) {
    if path.is_absolute()
        || path.as_os_str().is_empty()
        || path.has_root()
        || matches!(path.components().next(), Some(Component::Prefix(_)))
    {
        errors.push(format!(
            "{field} must be a non-empty relative path: '{}'",
            path.display()
        ));
        return;
    }
    validate_path_components(field, path, errors);
}

fn validate_path_components(field: &str, path: &Path, errors: &mut Vec<String>) {
    for component in path.components() {
        match component {
            Component::ParentDir | Component::CurDir => {
                errors.push(format!(
                    "{field} must not contain '.' or '..': '{}'",
                    path.display()
                ));
            }
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                let safe = !s.is_empty()
                    && s.chars().all(|c| {
                        c.is_ascii_alphanumeric()
                            || "._+-@".contains(c)
                            || (cfg!(windows) && c == ' ')
                    });
                if !safe {
                    errors.push(format!(
                        "{field} contains a path component outside the allowed [A-Za-z0-9._+@-] set: '{}'",
                        path.display()
                    ));
                }
            }
            _ => {}
        }
    }
}

fn under_any_root(path: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| path.starts_with(root) && path != root)
}

fn validate_health(health: &HealthConfig, errors: &mut Vec<String>) {
    if health.kind != "http" {
        errors.push(format!(
            "health.type '{}' is unsupported; expected 'http'",
            health.kind
        ));
    }
    if !is_loopback_http_url(&health.url) {
        errors.push("health.url must use HTTP loopback (127.0.0.1, localhost, or ::1)".to_owned());
    }
    if health.timeout_seconds == 0 || health.attempts == 0 || health.delay_seconds > 3600 {
        errors
            .push("health timeout/attempts must be non-zero and delay <= 3600 seconds".to_owned());
    }
}

fn is_loopback_http_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }

    if authority == "localhost" || authority == "127.0.0.1" || authority == "[::1]" {
        return true;
    }
    if let Some(port) = authority.strip_prefix("localhost:") {
        return valid_port(port);
    }
    if let Some(port) = authority.strip_prefix("127.0.0.1:") {
        return valid_port(port);
    }
    if let Some(port) = authority.strip_prefix("[::1]:") {
        return valid_port(port);
    }
    false
}

fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c9dc5u32;
    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

fn valid_port(port: &str) -> bool {
    port.parse::<u16>().map(|p| p != 0).unwrap_or(false)
}
