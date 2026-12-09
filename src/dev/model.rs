//! Workstation-side host profile and SSH identity value objects.

use crate::deploy_keys::DeployIdentityName;
use crate::error::{Result, RipuhError};
use crate::platform::HostPlatform;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct HostProfileName(String);

impl HostProfileName {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let bytes = value.as_bytes();
        let valid = (1..=64).contains(&bytes.len())
            && bytes[0].is_ascii_alphanumeric()
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));

        if valid {
            Ok(Self(value))
        } else {
            Err(RipuhError::Validation(format!(
                "invalid host profile name '{value}'"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HostProfileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct AdminCredentials {
    pub user: String,
    pub identity: PathBuf,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
pub struct Credentials {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<AdminCredentials>,
}

impl Credentials {
    fn is_empty(&self) -> bool {
        self.admin.is_none()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub struct HostProfile {
    pub schema: u32,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_deploy_user")]
    pub deploy_user: String,
    pub default_identity: String,
    #[serde(default)]
    pub platform: Option<HostPlatform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    #[serde(default, skip_serializing_if = "Credentials::is_empty")]
    pub credentials: Credentials,
}

fn default_port() -> u16 {
    22
}

fn default_deploy_user() -> String {
    "deploy".to_owned()
}

impl HostProfile {
    pub fn new(
        name: &HostProfileName,
        host: String,
        port: u16,
        identity: &DeployIdentityName,
    ) -> Result<Self> {
        let profile = Self {
            schema: 1,
            name: name.as_str().to_owned(),
            host,
            port,
            deploy_user: default_deploy_user(),
            default_identity: identity.as_str().to_owned(),
            platform: None,
            runtime: None,
            credentials: Credentials::default(),
        };
        profile.validate()?;
        Ok(profile)
    }

    pub fn validate(&self) -> Result<()> {
        HostProfileName::parse(self.name.clone())?;
        DeployIdentityName::parse(self.default_identity.clone())?;
        if self.schema != 1 {
            return Err(RipuhError::Validation(format!(
                "unsupported ripuhdev host profile schema {}",
                self.schema
            )));
        }
        if self.port == 0 {
            return Err(RipuhError::Validation(
                "SSH port must be between 1 and 65535".to_owned(),
            ));
        }
        validate_host(&self.host)?;
        validate_ssh_user(&self.deploy_user)?;
        if let Some(runtime) = &self.runtime {
            let valid = matches!(
                runtime.as_str(),
                "linux-x64" | "linux-arm64" | "windows-x64"
            ) && self
                .platform
                .is_some_and(|platform| runtime.starts_with(platform.as_str()));
            if !valid {
                return Err(RipuhError::Validation(
                    "cached runtime does not match the host platform".to_owned(),
                ));
            }
        }
        if let Some(admin) = &self.credentials.admin {
            validate_ssh_user(&admin.user)?;
            if !admin.identity.is_absolute() {
                return Err(RipuhError::Validation(
                    "stored administrator key path must be absolute".to_owned(),
                ));
            }
        }
        Ok(())
    }

    pub fn default_identity(&self) -> Result<DeployIdentityName> {
        DeployIdentityName::parse(self.default_identity.clone())
    }
}

pub fn validate_host(host: &str) -> Result<()> {
    let valid = !host.is_empty()
        && host.len() <= 255
        && !host
            .chars()
            .any(|character| character.is_whitespace() || character.is_control());
    if valid {
        Ok(())
    } else {
        Err(RipuhError::Validation(format!("invalid SSH host '{host}'")))
    }
}

pub fn validate_ssh_user(user: &str) -> Result<()> {
    let bytes = user.as_bytes();
    let valid = (1..=64).contains(&bytes.len())
        && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(RipuhError::Validation(format!("invalid SSH user '{user}'")))
    }
}

pub fn ssh_target(user: &str, host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("{user}@[{}]", host)
    } else {
        format!("{user}@{host}")
    }
}
