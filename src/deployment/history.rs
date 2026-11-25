//! Append-only structured deployment history.

use crate::app::AppName;
use crate::deployment::artifact::ReleaseId;
use crate::error::{Result, io_error};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentHistoryEvent {
    pub deployment_id: Uuid,
    pub unix_time: u64,
    pub application: String,
    pub release: String,
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone)]
pub struct DeploymentHistory {
    path: PathBuf,
}

impl DeploymentHistory {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn append(
        &self,
        id: Uuid,
        app: &AppName,
        release: &ReleaseId,
        phase: impl Into<String>,
        message: Option<String>,
    ) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
        }

        let event = DeploymentHistoryEvent {
            deployment_id: id,
            unix_time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            application: app.to_string(),
            release: release.to_string(),
            phase: phase.into(),
            message,
        };

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|error| io_error(&self.path, error))?;
        serde_json::to_writer(&mut file, &event).map_err(|error| {
            crate::RipuhError::Message(format!("failed to serialize deployment history: {error}"))
        })?;
        file.write_all(b"\n")
            .map_err(|error| io_error(&self.path, error))?;
        Ok(())
    }
}
