//! Private environment editing protocol between the operator and privileged helper.
use serde::{Deserialize, Serialize};

/// The revision identifies both the configured path and the original file bytes.
/// Neither message implements Debug: the text may contain credentials.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentSnapshot {
    pub revision: String,
    pub text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentReplacement {
    pub revision: String,
    pub text: String,
}
