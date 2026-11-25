//! Recoverable per-application deployment state.
//!
//! This JSON state improves diagnostics and history, while the platform activation pointer and service manager
//! remain authoritative if metadata is missing or damaged.

use crate::app::AppName;
use crate::config::RipuhPaths;
use crate::error::{io_error, Result};
use crate::util::atomic_file::write_atomic;
use serde::{Deserialize, Serialize};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRuntimeState {
    pub last_deployment_id: Option<String>,
    pub current_release: Option<String>,
    pub previous_release: Option<String>,
    pub last_deployment_status: Option<String>,
    pub last_deployment_unix_time: Option<u64>,
    #[serde(default)]
    pub degraded: bool,
    pub message: Option<String>,
}

#[derive(Clone)]
pub struct AppStateStore {
    paths: RipuhPaths,
}

impl AppStateStore {
    pub fn new(paths: RipuhPaths) -> Self {
        Self { paths }
    }

    fn path(&self, app: &AppName) -> std::path::PathBuf {
        self.paths.state_dir.join(format!("{app}.json"))
    }

    pub fn load(&self, app: &AppName) -> Result<AppRuntimeState> {
        let path = self.path(app);
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(|error| {
                crate::RipuhError::Validation(format!(
                    "invalid runtime state '{}': {error}",
                    path.display()
                ))
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(AppRuntimeState::default())
            }
            Err(error) => Err(io_error(&path, error)),
        }
    }

    pub fn save(&self, app: &AppName, state: &AppRuntimeState) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(state).map_err(|error| {
            crate::RipuhError::Message(format!("failed to serialize app state: {error}"))
        })?;
        bytes.push(b'\n');
        write_atomic(&self.path(app), &bytes, 0o644)
    }

    pub fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
}
