//! Windows-native lifecycle. SCM owns process recovery; W2 uses elevated local administration.
//! The W3 broker reuses these operations without accepting arbitrary privileged commands.

use crate::app::{AppConfig, AppName};
use crate::error::{Result, RipuhError};
use crate::platform::ServiceStatus;
use std::path::Path;

pub mod protocol;
#[cfg(windows)]
pub mod broker;
#[cfg(windows)]
mod pipe;

#[cfg(windows)]
pub mod scm;
#[cfg(windows)]
pub mod host;
#[cfg(windows)]
pub mod administration;
#[cfg(windows)]
mod process;

pub fn service_name(name: &AppName) -> String {
    format!("Ripuh.App.{name}")
}

pub fn service_account(name: &AppName) -> String {
    format!("NT SERVICE\\{}", service_name(name))
}

pub fn validate_w2_app(app: &AppConfig, apps_root: &Path, env_root: &Path) -> Result<()> {
    // Fixed destinations avoid case-insensitive aliases and cross-app overlap on NTFS.
    if app.install_root != apps_root.join(app.name.as_str())
        || app.environment_file != env_root.join(format!("{}.env", app.name))
    {
        return Err(RipuhError::Validation(
            "Windows W2 requires the default per-app install root and environment file".into(),
        ));
    }
    if !app.entrypoint.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) {
        return Err(RipuhError::Validation("Windows W2 entrypoint must be an .exe".into()));
    }
    let app_name = std::ffi::OsStr::new(app.name.as_str());
    let components = app.entrypoint.components().map(|part| part.as_os_str());
    for part in std::iter::once(app_name).chain(components) {
        let name = part.to_string_lossy();
        let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
        if name.ends_with('.') || name.ends_with(' ') || name.contains(':')
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
        {
            return Err(RipuhError::Validation("Windows entrypoint contains a reserved name".into()));
        }
    }
    Ok(())
}

/// SCM's numeric states are locale-independent. PID refers to the service wrapper.
pub fn map_status(state: u32, automatic: bool, pid: Option<u32>, failed: bool) -> ServiceStatus {
    let (active, sub) = match state {
        1 if failed => ("failed", "stopped"),
        1 => ("inactive", "stopped"),
        2 => ("activating", "start-pending"),
        3 => ("deactivating", "stop-pending"),
        4 => ("active", "running"),
        5 => ("activating", "continue-pending"),
        6 => ("deactivating", "pause-pending"),
        7 => ("inactive", "paused"),
        _ => ("unknown", "unknown"),
    };
    ServiceStatus {
        active_state: active.into(),
        sub_state: sub.into(),
        unit_file_state: if automatic { "enabled" } else { "disabled" }.into(),
        main_pid: pid.filter(|pid| *pid != 0),
    }
}

/// W2 environment files are literal UTF-8 KEY=value lines; no shell or variable expansion.
pub fn parse_environment(text: &str) -> Result<Vec<(String, String)>> {
    let mut entries = Vec::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') { continue; }
        let Some((key, value)) = line.split_once('=') else {
            return Err(RipuhError::Validation(format!("invalid environment line {}", index + 1)));
        };
        let key = key.trim();
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || value.contains('\0') {
            return Err(RipuhError::Validation(format!("invalid environment line {}", index + 1)));
        }
        entries.push((key.to_owned(), value.to_owned()));
    }
    Ok(entries)
}
