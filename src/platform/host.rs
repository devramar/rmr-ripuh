//! Explicit host-platform identity shared by bootstrap, diagnostics, and workstation probing.
//!
//! RIPUH keeps platform selection at the host boundary. Domain code should receive paths,
//! services, or other seams rather than repeatedly asking which OS it happens to run on.

use crate::error::{Result, RipuhError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostPlatform {
    Linux,
    Windows,
}

impl HostPlatform {
    pub const fn current() -> Self {
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(not(windows))]
        {
            Self::Linux
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }

    /// Parse the intentionally tiny output emitted by RIPUH's remote platform probes.
    pub fn parse_probe(value: &str) -> Result<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        if normalized.contains("windows") || normalized.contains("microsoft") {
            return Ok(Self::Windows);
        }
        if normalized == "linux" || normalized.starts_with("linux ") {
            return Ok(Self::Linux);
        }
        Err(RipuhError::UnsupportedPlatform(format!(
            "unable to identify remote host platform from '{value}'"
        )))
    }
}

impl std::fmt::Display for HostPlatform {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}
