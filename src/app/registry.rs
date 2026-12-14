//! Root-owned application registry and cross-application path validation.
//!
//! The registry is the trusted source of application identity after registration; callers
//! do not pass arbitrary service names or install roots across privileged boundaries.

use crate::app::{AppConfig, AppName, RawAppConfig, ValidationPolicy};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppRegistry {
    paths: RipuhPaths,
    policy: ValidationPolicy,
}

impl AppRegistry {
    pub fn new(paths: RipuhPaths) -> Self {
        let policy = ValidationPolicy::production(&paths);
        Self { paths, policy }
    }

    pub fn with_policy(paths: RipuhPaths, policy: ValidationPolicy) -> Self {
        Self { paths, policy }
    }

    pub fn paths(&self) -> &RipuhPaths {
        &self.paths
    }

    pub fn config_path(&self, name: &AppName) -> PathBuf {
        self.paths.apps_dir.join(format!("{name}.toml"))
    }

    pub fn validate_raw(&self, raw: RawAppConfig) -> Result<AppConfig> {
        let config = self.validate_platform(raw)?;
        self.validate_no_overlap(&config)?;
        Ok(config)
    }

    pub fn validate_new(&self, raw: RawAppConfig) -> Result<AppConfig> {
        raw.reject_retired_health()?;
        let config = self.validate_raw(raw)?;
        config.name.validate_cli_scope()?;
        if self.config_path(&config.name).exists() {
            return Err(RipuhError::AppAlreadyExists(config.name.to_string()));
        }
        Ok(config)
    }

    pub fn validate_edit(&self, raw: RawAppConfig) -> Result<AppConfig> {
        raw.reject_retired_health()?;
        let config = self.validate_raw(raw)?;
        let previous = self.load(&config.name)?;
        if config.install_root != previous.install_root
            || config.environment_file != previous.environment_file
            || config.service_user != previous.service_user
        {
            return Err(RipuhError::Validation("install_root, environment_file and service_user cannot be changed on an existing service".into()));
        }
        Ok(config)
    }

    fn validate_platform(&self, raw: RawAppConfig) -> Result<AppConfig> {
        let config = self.policy.validate(raw)?;
        if self.paths.platform == crate::platform::HostPlatform::Windows {
            crate::platform::windows::validate_w2_app(
                &config,
                &self.paths.apps_root,
                &self.paths.env_dir,
            )?;
        }
        Ok(config)
    }

    pub fn register(&self, raw: RawAppConfig) -> Result<AppConfig> {
        let config = self.validate_raw(raw)?;
        let path = self.config_path(&config.name);
        if path.exists() {
            return Err(RipuhError::AppAlreadyExists(config.name.to_string()));
        }
        fs::create_dir_all(&self.paths.apps_dir).map_err(|e| io_error(&self.paths.apps_dir, e))?;
        let text = toml::to_string_pretty(&config.to_raw())?;
        write_atomic(&path, text.as_bytes(), 0o644)?;
        Ok(config)
    }

    pub fn load(&self, name: &AppName) -> Result<AppConfig> {
        let path = self.config_path(name);
        let text = fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                RipuhError::AppNotFound(name.to_string())
            } else {
                io_error(&path, e)
            }
        })?;
        let mut raw: RawAppConfig = toml::from_str(&text)?;
        if raw.health.take().is_some() {
            eprintln!(
                "warning: {name}: legacy [health] policy is retired; remove it with config edit"
            );
        }
        let config = self.validate_platform(raw)?;
        if &config.name != name {
            return Err(RipuhError::Validation(format!(
                "registry filename '{}' does not match config name '{}'",
                name, config.name
            )));
        }
        Ok(config)
    }

    pub fn list(&self) -> Result<Vec<AppConfig>> {
        let mut apps = Vec::new();
        let entries = match fs::read_dir(&self.paths.apps_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(apps),
            Err(e) => return Err(io_error(&self.paths.apps_dir, e)),
        };
        for entry in entries {
            let entry = entry.map_err(RipuhError::PlainIo)?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let name = AppName::parse(stem.to_owned())?;
            apps.push(self.load(&name)?);
        }
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(apps)
    }

    pub fn remove_registration(&self, name: &AppName) -> Result<()> {
        let path = self.config_path(name);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(RipuhError::AppNotFound(name.to_string()))
            }
            Err(e) => Err(io_error(&path, e)),
        }
    }

    pub fn raw_text(&self, name: &AppName) -> Result<String> {
        let config = self.load(name)?;
        Ok(toml::to_string_pretty(&config.to_raw())?)
    }

    fn validate_no_overlap(&self, candidate: &AppConfig) -> Result<()> {
        for existing in self.list_without_overlap_check()? {
            if existing.name == candidate.name {
                continue;
            }
            if paths_overlap(&existing.environment_file, &candidate.environment_file) {
                return Err(RipuhError::Validation(format!(
                    "environment_file overlaps application '{}'",
                    existing.name
                )));
            }
            if paths_overlap(&existing.install_root, &candidate.install_root) {
                return Err(RipuhError::Validation(format!(
                    "install_root '{}' overlaps application '{}' at '{}'",
                    candidate.install_root.display(),
                    existing.name,
                    existing.install_root.display()
                )));
            }
        }
        Ok(())
    }

    fn list_without_overlap_check(&self) -> Result<Vec<AppConfig>> {
        let mut apps = Vec::new();
        let entries = match fs::read_dir(&self.paths.apps_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(apps),
            Err(e) => return Err(io_error(&self.paths.apps_dir, e)),
        };
        for entry in entries {
            let entry = entry.map_err(RipuhError::PlainIo)?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                return Err(RipuhError::Validation(format!(
                    "registry file has a non-UTF8/invalid name: {}",
                    path.display()
                )));
            };
            let file_name = AppName::parse(stem.to_owned())?;
            let text = fs::read_to_string(&path).map_err(|e| io_error(&path, e))?;
            let mut raw: RawAppConfig = toml::from_str(&text)?;
            if raw.health.take().is_some() {
                eprintln!(
                    "warning: {file_name}: legacy [health] policy is retired; remove it with config edit"
                );
            }
            let config = self.validate_platform(raw)?;
            if config.name != file_name {
                return Err(RipuhError::Validation(format!(
                    "registry filename '{}' does not match config name '{}'",
                    file_name, config.name
                )));
            }
            apps.push(config);
        }
        Ok(apps)
    }
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}
