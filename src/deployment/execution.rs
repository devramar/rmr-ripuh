//! Bounded per-release completed execution summaries. Only trusted lifecycle code writes these;
//! the app launcher reads a root-published invocation binding before exec.
use super::{ReleaseId, ReleaseStore, activation};
use crate::app::AppConfig;
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    NotYetRun,
    Running,
    Succeeded,
    Failed,
    Stopped,
    Unknown,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotYetRun => "No completed run",
            Self::Running => "Running",
            Self::Succeeded => "Succeeded",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRecord {
    pub release: String,
    pub invocation: Option<String>,
    pub started: Option<u64>,
    pub ended: Option<u64>,
    pub outcome: Outcome,
    pub exit_code: Option<i32>,
    pub native_result: Option<String>,
    pub signal: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn valid_invocation(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) && id.bytes().any(|b| b != b'0')
}
fn binding(app: &AppConfig) -> PathBuf {
    app.install_root.join("execution-current.json")
}
fn record_path(app: &AppConfig, id: &ReleaseId) -> PathBuf {
    app.install_root
        .join("execution-history")
        .join(format!("{id}.json"))
}
fn load(path: &Path) -> Result<Option<RunRecord>> {
    activation::check_ordinary(path)?;
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(path, e)),
    };
    if !meta.is_file() || meta.len() > 8192 {
        return Err(RipuhError::Validation(
            "invalid execution record file".into(),
        ));
    }
    let record: RunRecord = serde_json::from_slice(&fs::read(path).map_err(|e| io_error(path, e))?)
        .map_err(|e| RipuhError::Validation(format!("invalid execution record: {e}")))?;
    ReleaseId::parse(record.release.as_str())?;
    if record
        .invocation
        .as_deref()
        .is_some_and(|id| !valid_invocation(id))
    {
        return Err(RipuhError::Validation(
            "invalid execution invocation".into(),
        ));
    }
    Ok(Some(record))
}
fn save(path: &Path, record: &RunRecord) -> Result<()> {
    activation::check_ordinary(path)?;
    let bytes = serde_json::to_vec(record)
        .map_err(|e| RipuhError::Message(format!("serialize execution record: {e}")))?;
    write_atomic(path, &bytes, 0o644)
}

/// Called only after publication of a new Linux release, before activation.
pub fn installed(app: &AppConfig, id: &ReleaseId) -> Result<()> {
    save(
        &record_path(app, id),
        &RunRecord {
            release: id.to_string(),
            invocation: None,
            started: None,
            ended: None,
            outcome: Outcome::NotYetRun,
            exit_code: None,
            native_result: None,
            signal: None,
        },
    )
}
pub fn forget(app: &AppConfig, id: &ReleaseId) -> Result<()> {
    let path = record_path(app, id);
    activation::check_ordinary(&path)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(path, e)),
    }
}
/// Returns only completed history (or the initial no-completion marker), never
/// a currently running invocation. Legacy Running summaries are not evidence.
pub fn last(app: &AppConfig, id: &ReleaseId) -> Result<Option<RunRecord>> {
    let record = load(&record_path(app, id))?;
    if record.as_ref().is_some_and(|r| r.release != id.as_str()) {
        return Err(RipuhError::Validation(
            "execution record release mismatch".into(),
        ));
    }
    // Older W4.2h builds overwrote the completed summary when a run began.
    // Those records cannot establish the last completed outcome, even if the
    // invocation is still running. Keep the on-disk format backward compatible.
    Ok(record.filter(|r| r.outcome != Outcome::Running))
}

/// Root ExecStartPre snapshots the release exactly once. The unprivileged launcher
/// must use this binding, not reread a possibly changed active-release marker.
/// Never overwrite the last completed summary on start or automatic restart.
pub fn begin(app: &AppConfig, invocation: &str) -> Result<()> {
    if !valid_invocation(invocation) {
        return Err(RipuhError::Validation(
            "invalid systemd invocation ID".into(),
        ));
    }
    let id = ReleaseStore::current_release(app)?.ok_or_else(|| {
        RipuhError::Message(format!(
            "{} has no active release; deploy an artifact first",
            app.name
        ))
    })?;
    let record = RunRecord {
        release: id.to_string(),
        invocation: Some(invocation.into()),
        started: Some(now()),
        ended: None,
        outcome: Outcome::Running,
        exit_code: None,
        native_result: None,
        signal: None,
    };
    save(&binding(app), &record)
}

pub fn bound_release(app: &AppConfig, invocation: &str) -> Result<Option<ReleaseId>> {
    if !valid_invocation(invocation) {
        return Ok(None);
    }
    let Some(record) = load(&binding(app))? else {
        return Ok(None);
    };
    if record.invocation.as_deref() != Some(invocation) || record.outcome != Outcome::Running {
        return Ok(None);
    }
    let id = ReleaseId::parse(record.release)?;
    activation::installed(&app.install_root, &id)?;
    Ok(Some(id))
}

/// Native systemd outcome, never application-reported status or endpoint probing.
/// A clean signal is labelled Stopped; systemd cannot establish who sent it.
pub fn finish(
    app: &AppConfig,
    invocation: &str,
    result: &str,
    code: &str,
    status: &str,
) -> Result<()> {
    if !valid_invocation(invocation) {
        return Err(RipuhError::Validation(
            "invalid systemd invocation ID".into(),
        ));
    }
    let Some(mut record) = load(&binding(app))? else {
        return Ok(());
    };
    if record.invocation.as_deref() != Some(invocation) || record.outcome != Outcome::Running {
        return Ok(());
    }
    let id = ReleaseId::parse(record.release.as_str())?;
    record.ended = Some(now());
    record.exit_code = if code == "exited" {
        status.parse().ok()
    } else {
        None
    };
    record.signal = matches!(code, "killed" | "dumped").then(|| status.chars().take(64).collect());
    record.native_result = Some(result.chars().take(128).collect());
    record.outcome = match (result, code, record.exit_code) {
        ("success", "exited", Some(0)) => Outcome::Succeeded,
        ("success", "killed", _) => Outcome::Stopped,
        ("success", _, _) => Outcome::Unknown,
        ("", _, _) => Outcome::Unknown,
        _ => Outcome::Failed,
    };
    save(&record_path(app, &id), &record)?;
    save(&binding(app), &record)
}
