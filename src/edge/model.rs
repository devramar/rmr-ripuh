//! Validated edge-route domain types.
//!
//! Public hostnames and loopback-only upstreams are normalised here before they reach the
//! provider renderer, keeping routing policy independent from configuration text generation.

use crate::app::AppName;
use crate::error::{Result, RipuhError};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct EdgeHost(String);

impl EdgeHost {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into().to_ascii_lowercase();
        if value.len() > 253 || value.is_empty() || value.ends_with('.') {
            return Err(RipuhError::Validation(format!(
                "invalid edge hostname '{value}'"
            )));
        }

        let labels: Vec<&str> = value.split('.').collect();
        if labels.len() < 2
            || labels.iter().any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || !label.as_bytes()[0].is_ascii_alphanumeric()
                    || !label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
        {
            return Err(RipuhError::Validation(format!(
                "edge hostname '{value}' must be a DNS hostname using lowercase letters, \
                 digits, '-' and '.'"
            )));
        }

        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EdgeHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TlsMode {
    None,
    Auto,
}

impl TlsMode {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "none" => Ok(Self::None),
            "auto" => Ok(Self::Auto),
            other => Err(RipuhError::Validation(format!(
                "unsupported TLS mode '{other}'; expected none or auto"
            ))),
        }
    }
}

impl fmt::Display for TlsMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "none",
            Self::Auto => "auto",
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RawEdgeRoute {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub host: String,
    pub app: String,
    pub upstream: String,
    #[serde(default = "default_tls")]
    pub tls: TlsMode,
}

fn default_schema() -> u32 {
    1
}

fn default_tls() -> TlsMode {
    TlsMode::None
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EdgeRoute {
    pub host: EdgeHost,
    pub app: AppName,
    pub upstream: String,
    pub tls: TlsMode,
}

impl EdgeRoute {
    pub fn validate(raw: RawEdgeRoute) -> Result<Self> {
        if raw.schema != 1 {
            return Err(RipuhError::Validation(format!(
                "unsupported edge route schema {}; expected 1",
                raw.schema
            )));
        }

        Ok(Self {
            host: EdgeHost::parse(raw.host)?,
            app: AppName::parse(raw.app)?,
            upstream: validate_upstream(&raw.upstream)?,
            tls: raw.tls,
        })
    }

    pub fn to_raw(&self) -> RawEdgeRoute {
        RawEdgeRoute {
            schema: 1,
            host: self.host.to_string(),
            app: self.app.to_string(),
            upstream: self.upstream.clone(),
            tls: self.tls,
        }
    }
}

fn validate_upstream(value: &str) -> Result<String> {
    let rest = value.strip_prefix("http://").ok_or_else(|| {
        RipuhError::Validation("edge upstream must use http:// and bind to loopback".to_owned())
    })?;

    if rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.chars().any(char::is_whitespace)
    {
        return Err(RipuhError::Validation(format!(
            "invalid loopback upstream '{value}'"
        )));
    }

    let (host, port) = if let Some(port) = rest.strip_prefix("127.0.0.1:") {
        ("127.0.0.1", port)
    } else if let Some(port) = rest.strip_prefix("localhost:") {
        ("127.0.0.1", port)
    } else if let Some(port) = rest.strip_prefix("[::1]:") {
        ("[::1]", port)
    } else {
        return Err(RipuhError::Validation(format!(
            "edge upstream '{value}' must target 127.0.0.1, localhost, or ::1"
        )));
    };

    let port: u16 = port
        .parse()
        .map_err(|_| RipuhError::Validation(format!("invalid upstream port in '{value}'")))?;
    if port == 0 {
        return Err(RipuhError::Validation(
            "upstream port must be between 1 and 65535".to_owned(),
        ));
    }

    Ok(format!("http://{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_is_loopback_only() {
        assert!(validate_upstream("http://127.0.0.1:7248").is_ok());
        assert!(validate_upstream("http://localhost:7248").is_ok());
        assert!(validate_upstream("http://10.0.0.5:7248").is_err());
        assert!(validate_upstream("https://127.0.0.1:7248").is_err());
    }
}
