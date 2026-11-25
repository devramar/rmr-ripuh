//! Hook identifiers, supported lifecycle events, and validated hook configuration.

use crate::app::AppName;
use crate::error::{Result, RipuhError};
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

pub const KNOWN_EVENTS: &[&str] = &[
    "artifact.received",
    "artifact.validated",
    "artifact.rejected",
    "deploy.started",
    "deploy.pre_activate",
    "deploy.post_activate",
    "deploy.succeeded",
    "deploy.failed",
    "health.passed",
    "health.failed",
    "rollback.started",
    "rollback.succeeded",
    "rollback.failed",
    "service.started",
    "service.stopped",
    "service.restarted",
    "service.failed",
    "updater.error",
    "edge.config.validated",
    "edge.config.rejected",
    "edge.reloaded",
    "edge.reload_failed",
    "route.activated",
    "route.removed",
    "tls.issue.started",
    "tls.issue.succeeded",
    "tls.issue.failed",
    "tls.renewed",
    "tls.reload.failed",
];

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct HookId(String);

impl HookId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        Uuid::parse_str(&value)
            .map_err(|_| RipuhError::Validation(format!("invalid hook id '{value}'")))?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for HookId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for HookId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RawHookConfig {
    pub schema: u32,
    pub id: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default)]
    pub order: i32,
    pub timeout_seconds: u32,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_run_as")]
    pub run_as: String,
}

fn default_enabled() -> bool {
    true
}

fn default_run_as() -> String {
    "updater".to_owned()
}

#[derive(Clone, Debug)]
pub struct HookConfig {
    pub id: HookId,
    pub event: String,
    pub app: Option<AppName>,
    pub order: i32,
    pub timeout_seconds: u32,
    pub enabled: bool,
    pub run_as: String,
}

impl HookConfig {
    pub fn validate(raw: RawHookConfig) -> Result<Self> {
        let mut errors = Vec::new();
        if raw.schema != 1 {
            errors.push(format!("unsupported hook schema {}", raw.schema));
        }
        let id =
            HookId::parse(raw.id).map_err(|error| RipuhError::Validation(error.to_string()))?;
        if !KNOWN_EVENTS.contains(&raw.event.as_str()) {
            errors.push(format!("unknown hook event '{}'", raw.event));
        }
        let app = raw.app.map(AppName::parse).transpose()?;
        if !(1..=3600).contains(&raw.timeout_seconds) {
            errors.push("hook timeout_seconds must be between 1 and 3600".to_owned());
        }
        if raw.run_as != "updater" {
            errors.push("RIPUH 1.0 supports only run_as='updater'".to_owned());
        }
        if !errors.is_empty() {
            return Err(RipuhError::Validation(
                errors
                    .into_iter()
                    .map(|error| format!("- {error}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }

        Ok(Self {
            id,
            event: raw.event,
            app,
            order: raw.order,
            timeout_seconds: raw.timeout_seconds,
            enabled: raw.enabled,
            run_as: raw.run_as,
        })
    }

    pub fn to_raw(&self) -> RawHookConfig {
        RawHookConfig {
            schema: 1,
            id: self.id.to_string(),
            event: self.event.clone(),
            app: self.app.as_ref().map(ToString::to_string),
            order: self.order,
            timeout_seconds: self.timeout_seconds,
            enabled: self.enabled,
            run_as: self.run_as.clone(),
        }
    }

    pub fn is_gate(&self) -> bool {
        matches!(
            self.event.as_str(),
            "deploy.pre_activate" | "deploy.post_activate"
        )
    }
}
