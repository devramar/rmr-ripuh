//! Trusted lifecycle hook execution and hook-history recording.

use crate::app::AppName;
use crate::config::RipuhPaths;
use crate::deployment::{DeploymentContext, DeploymentEvents};
use crate::error::{Result, RipuhError, io_error};
use crate::hooks::{HookConfig, HookId, HookRegistry};
use crate::util::command::{CommandRunner, CommandSpec};
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default)]
pub struct HookContext {
    pub app: Option<AppName>,
    pub release: Option<String>,
    pub previous_release: Option<String>,
    pub release_dir: Option<String>,
    pub current: Option<String>,
    pub deploy_id: Option<String>,
    pub artifact: Option<String>,
    pub message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HookHistory<'a> {
    unix_time: u64,
    hook_id: &'a str,
    event: &'a str,
    application: Option<&'a str>,
    success: bool,
    exit_code: Option<i32>,
    message: Option<String>,
}

pub struct HookDispatcher<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
    registry: HookRegistry,
    hook_depth: u32,
}

impl<'a, R: CommandRunner> HookDispatcher<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths, hook_depth: u32) -> Self {
        Self {
            runner,
            registry: HookRegistry::new(paths.clone()),
            paths,
            hook_depth,
        }
    }

    pub fn suppressed(&self) -> bool {
        self.hook_depth > 0
    }

    /// Dispatch one lifecycle event.
    ///
    /// Gate hooks fail the caller immediately. Observer failures are collected so callers
    /// can log them without turning notification/telemetry problems into deployment policy.
    pub fn dispatch(&self, event: &str, ctx: &HookContext, gate: bool) -> Result<()> {
        if self.suppressed() || matches!(event, "health.passed" | "health.failed") {
            return Ok(());
        }

        let hooks = self.registry.matching(event, ctx.app.as_ref())?;
        let mut first_error = None;
        for hook in hooks {
            if let Err(error) = self.execute(&hook, event, ctx) {
                if gate {
                    return Err(error);
                }
                tracing::warn!(hook = %hook.id, event, error = %error, "observer hook failed");
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }

        if gate {
            Ok(())
        } else {
            match first_error {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
    }

    pub fn test(&self, id: &HookId) -> Result<()> {
        let hook = self.registry.load(id)?;
        if matches!(hook.event.as_str(), "health.passed" | "health.failed") {
            return Err(RipuhError::Validation(
                "application health hooks are retired".into(),
            ));
        }
        self.execute(
            &hook,
            "hook.test",
            &HookContext {
                app: hook.app.clone(),
                ..Default::default()
            },
        )
    }

    fn execute(&self, hook: &HookConfig, event: &str, ctx: &HookContext) -> Result<()> {
        let script = self.registry.script_path(&hook.id);
        let timeout = format!("{}s", hook.timeout_seconds);
        let mut spec = CommandSpec::new("timeout")
            .args([
                "--signal=TERM",
                "--kill-after=5s",
                timeout.as_str(),
                "runuser",
                "--user",
                hook.run_as.as_str(),
                "--",
            ])
            .arg(script.as_os_str());

        // The depth marker survives the updater's narrowly scoped sudo boundary. Nested
        // ripuh calls remain useful, but nested lifecycle dispatch is suppressed to avoid
        // recursive hook/service loops.
        let depth = (self.hook_depth + 1).to_string();
        spec = spec
            .env("RIPUH_EVENT", event)
            .env("RIPUH_HOOK_ID", hook.id.as_str())
            .env("RIPUH_HOOK_DEPTH", depth);
        if let Some(value) = &ctx.app {
            spec = spec.env("RIPUH_APP", value.as_str());
        }
        if let Some(value) = &ctx.release {
            spec = spec.env("RIPUH_RELEASE", value);
        }
        if let Some(value) = &ctx.previous_release {
            spec = spec.env("RIPUH_PREVIOUS_RELEASE", value);
        }
        if let Some(value) = &ctx.release_dir {
            spec = spec.env("RIPUH_RELEASE_DIR", value);
        }
        if let Some(value) = &ctx.current {
            spec = spec.env("RIPUH_CURRENT", value);
        }
        if let Some(value) = &ctx.deploy_id {
            spec = spec.env("RIPUH_DEPLOY_ID", value);
        }
        if let Some(value) = &ctx.artifact {
            spec = spec.env("RIPUH_ARTIFACT", value);
        }

        let output = self.runner.run(&spec)?;
        let success = output.is_success();
        let code = output.code;
        let message = if success {
            ctx.message.clone()
        } else {
            Some(format!(
                "{}{}",
                output.stderr_string(),
                if output.code == Some(124) {
                    " (hook timed out)"
                } else {
                    ""
                }
            ))
        };
        self.record(hook, event, ctx, success, code, message.clone())?;

        if success {
            Ok(())
        } else {
            Err(RipuhError::Message(format!(
                "hook {} for '{}' failed with {:?}: {}",
                hook.id,
                event,
                code,
                message.unwrap_or_default()
            )))
        }
    }

    fn record(
        &self,
        hook: &HookConfig,
        event: &str,
        ctx: &HookContext,
        success: bool,
        exit_code: Option<i32>,
        message: Option<String>,
    ) -> Result<()> {
        fs::create_dir_all(&self.paths.history_dir)
            .map_err(|err| io_error(&self.paths.history_dir, err))?;
        let path = self.paths.history_dir.join("hooks.jsonl");
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|err| io_error(&path, err))?;
        let record = HookHistory {
            unix_time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            hook_id: hook.id.as_str(),
            event,
            application: ctx.app.as_ref().map(AppName::as_str),
            success,
            exit_code,
            message,
        };
        serde_json::to_writer(&mut file, &record).map_err(|err| {
            RipuhError::Message(format!("failed to serialize hook history: {err}"))
        })?;
        file.write_all(b"\n").map_err(|err| io_error(&path, err))?;
        Ok(())
    }
}

impl<R: CommandRunner> DeploymentEvents for HookDispatcher<'_, R> {
    fn gate(&self, event: &str, ctx: &DeploymentContext) -> Result<()> {
        self.dispatch(event, &hook_context(ctx, None), true)
    }

    fn observe(&self, event: &str, ctx: &DeploymentContext, message: Option<&str>) -> Result<()> {
        self.dispatch(event, &hook_context(ctx, message), false)
    }
}

fn hook_context(ctx: &DeploymentContext, message: Option<&str>) -> HookContext {
    HookContext {
        app: Some(ctx.app.clone()),
        release: Some(ctx.release.to_string()),
        previous_release: ctx.previous_release.as_ref().map(ToString::to_string),
        deploy_id: Some(ctx.deployment_id.to_string()),
        artifact: ctx.artifact.as_ref().map(|path| path.display().to_string()),
        message: message.map(ToOwned::to_owned),
        ..Default::default()
    }
}
