//! Root-owned trusted hook registry.

use crate::app::AppName;
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::hooks::{HookConfig, HookId, RawHookConfig};
use crate::util::atomic_file::write_atomic;
use std::fs;
use std::path::PathBuf;

#[derive(Clone)]
pub struct HookRegistry {
    paths: RipuhPaths,
}

impl HookRegistry {
    pub fn new(paths: RipuhPaths) -> Self {
        Self { paths }
    }

    fn dir(&self, id: &HookId) -> PathBuf {
        self.paths.hooks_dir.join(id.as_str())
    }

    pub fn script_path(&self, id: &HookId) -> PathBuf {
        self.dir(id).join("hook.sh")
    }

    fn config_path(&self, id: &HookId) -> PathBuf {
        self.dir(id).join("hook.toml")
    }

    /// Copy a hook into trusted storage. The caller's source path is never retained.
    pub fn install(
        &self,
        event: String,
        app: Option<AppName>,
        order: i32,
        timeout_seconds: u32,
        script: &[u8],
    ) -> Result<HookConfig> {
        if matches!(event.as_str(), "health.passed" | "health.failed") {
            return Err(RipuhError::Validation(
                "application health hooks are retired".into(),
            ));
        }
        if script.is_empty() || script.len() > 1024 * 1024 {
            return Err(RipuhError::Validation(
                "hook script must be 1 byte to 1 MiB".to_owned(),
            ));
        }
        if !script.starts_with(b"#!") {
            return Err(RipuhError::Validation(
                "hook script must begin with a shebang (#!)".to_owned(),
            ));
        }
        if script.contains(&0) {
            return Err(RipuhError::Validation(
                "hook script must not contain NUL bytes".to_owned(),
            ));
        }

        let id = HookId::new();
        let raw = RawHookConfig {
            schema: 1,
            id: id.to_string(),
            event,
            app: app.map(|value| value.to_string()),
            order,
            timeout_seconds,
            enabled: true,
            run_as: "updater".to_owned(),
        };
        let config = HookConfig::validate(raw)?;
        let dir = self.dir(&id);
        fs::create_dir_all(&dir).map_err(|err| io_error(&dir, err))?;

        let result = (|| -> Result<()> {
            write_atomic(&self.script_path(&id), script, 0o755)?;
            let text = toml::to_string_pretty(&config.to_raw())?;
            write_atomic(&self.config_path(&id), text.as_bytes(), 0o644)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&dir);
        }
        result?;
        Ok(config)
    }

    pub fn load(&self, id: &HookId) -> Result<HookConfig> {
        let path = self.config_path(id);
        let text = fs::read_to_string(&path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                RipuhError::Message(format!("hook '{id}' is not registered"))
            } else {
                io_error(&path, err)
            }
        })?;
        let raw: RawHookConfig = toml::from_str(&text)?;
        let config = HookConfig::validate(raw)?;
        if matches!(config.event.as_str(), "health.passed" | "health.failed") {
            eprintln!(
                "warning: hook {id} subscribes to a retired health event; remove it or replace it with a non-health hook"
            );
        }
        if &config.id != id {
            return Err(RipuhError::Validation(format!(
                "hook config id '{}' does not match directory '{id}'",
                config.id
            )));
        }

        let script = self.script_path(id);
        if !script.is_file() {
            return Err(RipuhError::Validation(format!(
                "hook script is missing: {}",
                script.display()
            )));
        }
        Ok(config)
    }

    pub fn list(&self) -> Result<Vec<HookConfig>> {
        let mut hooks = Vec::new();
        let entries = match fs::read_dir(&self.paths.hooks_dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(hooks),
            Err(err) => return Err(io_error(&self.paths.hooks_dir, err)),
        };

        for entry in entries {
            let entry = entry.map_err(RipuhError::PlainIo)?;
            if !entry.file_type().map_err(RipuhError::PlainIo)?.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
                continue;
            };
            hooks.push(self.load(&HookId::parse(name)?)?);
        }

        hooks.sort_by(|left, right| {
            (left.order, left.id.as_str()).cmp(&(right.order, right.id.as_str()))
        });
        Ok(hooks)
    }

    pub fn matching(&self, event: &str, app: Option<&AppName>) -> Result<Vec<HookConfig>> {
        Ok(self
            .list()?
            .into_iter()
            .filter(|hook| {
                hook.enabled
                    && hook.event == event
                    && match (&hook.app, app) {
                        (None, _) => true,
                        (Some(expected), Some(actual)) => expected == actual,
                        _ => false,
                    }
            })
            .collect())
    }

    pub fn set_enabled(&self, id: &HookId, enabled: bool) -> Result<HookConfig> {
        let mut config = self.load(id)?;
        if enabled && matches!(config.event.as_str(), "health.passed" | "health.failed") {
            return Err(RipuhError::Validation(
                "application health hooks are retired".into(),
            ));
        }
        config.enabled = enabled;
        let text = toml::to_string_pretty(&config.to_raw())?;
        write_atomic(&self.config_path(id), text.as_bytes(), 0o644)?;
        Ok(config)
    }

    pub fn remove(&self, id: &HookId) -> Result<()> {
        self.load(id)?;
        let dir = self.dir(id);
        fs::remove_dir_all(&dir).map_err(|err| io_error(&dir, err))
    }
}
