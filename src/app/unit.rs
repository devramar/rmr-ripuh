//! Generated systemd application units and guarded unit-file ownership.
//!
//! Application units are deterministic output from validated `AppConfig`. RIPUH refuses to
//! overwrite or remove a unit whose bytes no longer match that generated definition. The default
//! sandbox is deliberately compatible with ordinary web/background services; JIT-sensitive
//! restrictions such as `MemoryDenyWriteExecute` are not enabled globally.

use crate::app::{AppConfig, AppName};
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::PathBuf;

pub struct SystemdUnitRenderer;

impl SystemdUnitRenderer {
    pub fn render(config: &AppConfig) -> String {
        let old = Self::render_legacy(config);
        let tracked = old.replace(
            &format!("ExecStart=/usr/lib/ripuh/ripuh-host app {}\n", config.name),
            &format!("ExecStartPre=!/usr/lib/ripuh/ripuh-host run-begin {0}\nExecStart=/usr/lib/ripuh/ripuh-host app-tracked {0}\nExecStopPost=-!/usr/lib/ripuh/ripuh-host run-end {0}\n", config.name),
        );
        tracked.replace(
            "Restart=always\n",
            &format!(
                "UnsetEnvironment={}\nRestart=always\n",
                super::config::CALLBACK_UNSET_ENV.join(" ")
            ),
        )
    }

    /// Exact W4.2g renderer, used only to identify owned legacy units on upgrade.
    pub fn render_legacy(config: &AppConfig) -> String {
        let description = if config.description.is_empty() {
            config.name.to_string()
        } else {
            config.description.clone()
        };
        format!(
            "[Unit]\nDescription=RIPUH application: {description}\nAfter=network.target\n\n\
             [Service]\nType=simple\nUser={user}\nGroup={user}\nWorkingDirectory=/\n\
             ExecStart=/usr/lib/ripuh/ripuh-host app {app}\nEnvironmentFile={env}\nRestart=always\nRestartSec=5\n\
             NoNewPrivileges=true\nPrivateTmp=true\nPrivateDevices=true\nProtectSystem=full\nProtectHome=true\n\
             ProtectKernelTunables=true\nProtectKernelModules=true\nProtectKernelLogs=true\n\
             ProtectControlGroups=true\nProtectClock=true\nLockPersonality=true\nRestrictSUIDSGID=true\n\
             RestrictRealtime=true\nRemoveIPC=true\nUMask=0077\n\n[Install]\nWantedBy=multi-user.target\n",
            user = config.service_user.as_str(),
            app = config.name,
            env = config.environment_file.display(),
        )
    }
}

pub struct SystemdUnitStore<'a, R: CommandRunner> {
    runner: &'a R,
    unit_dir: PathBuf,
}

impl<'a, R: CommandRunner> SystemdUnitStore<'a, R> {
    pub fn new(runner: &'a R, unit_dir: impl Into<PathBuf>) -> Self {
        Self {
            runner,
            unit_dir: unit_dir.into(),
        }
    }

    pub fn path_for(&self, app: &AppName) -> PathBuf {
        self.unit_dir.join(app.service_name())
    }

    /// Installs a generated unit without silently taking ownership of an unrelated
    /// pre-existing unit. An identical orphaned unit is recoverable/idempotent.
    pub fn install(&self, config: &AppConfig) -> Result<()> {
        fs::create_dir_all(&self.unit_dir).map_err(|e| io_error(&self.unit_dir, e))?;
        let path = self.path_for(&config.name);
        let desired = SystemdUnitRenderer::render(config);
        let previous = match fs::read(&path) {
            Ok(bytes) => {
                if bytes != desired.as_bytes() {
                    return Err(RipuhError::Validation(format!(
                        "refusing to overwrite existing non-matching systemd unit '{}'",
                        path.display()
                    )));
                }
                Some(bytes)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(io_error(&path, e)),
        };

        write_atomic(&path, desired.as_bytes(), 0o644)?;
        if let Err(error) = self.daemon_reload() {
            match previous {
                Some(bytes) => {
                    let _ = write_atomic(&path, &bytes, 0o644);
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
            let _ = self.daemon_reload();
            return Err(error);
        }
        Ok(())
    }

    /// Upgrade only a byte-for-byte owned W4.2g unit; do not restart the service.
    pub fn migrate_execution_tracking(&self, config: &AppConfig) -> Result<()> {
        let path = self.path_for(&config.name);
        crate::deployment::activation::check_ordinary(&path)?;
        let previous = fs::read(&path).map_err(|e| io_error(&path, e))?;
        let desired = SystemdUnitRenderer::render(config);
        if previous == desired.as_bytes() {
            return Ok(());
        }
        if previous != SystemdUnitRenderer::render_legacy(config).as_bytes() {
            return Err(RipuhError::Validation(format!(
                "refusing to migrate non-matching systemd unit '{}'",
                path.display()
            )));
        }
        // Do not silently reinterpret an existing operator environment as a
        // privileged callback environment. Non-portable legacy files need review.
        crate::deployment::activation::check_ordinary(&config.environment_file)?;
        match fs::read_to_string(&config.environment_file) {
            Ok(text) => crate::app::validate_environment_input(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(&config.environment_file, error)),
        }
        write_atomic(&path, desired.as_bytes(), 0o644)?;
        if let Err(error) = self.daemon_reload() {
            write_atomic(&path, &previous, 0o644)?;
            self.daemon_reload()?;
            return Err(error);
        }
        Ok(())
    }

    pub fn replace(&self, old: &AppConfig, new: &AppConfig) -> Result<()> {
        let path = self.path_for(&old.name);
        if old.name != new.name || !self.matches(old)? {
            return Err(RipuhError::Validation(
                "refusing to replace a non-matching systemd unit".into(),
            ));
        }
        let previous = SystemdUnitRenderer::render(old);
        let desired = SystemdUnitRenderer::render(new);
        if previous == desired {
            return Ok(());
        }
        write_atomic(&path, desired.as_bytes(), 0o644)?;
        if let Err(error) = self.daemon_reload() {
            let restore =
                write_atomic(&path, previous.as_bytes(), 0o644).and_then(|_| self.daemon_reload());
            return match restore {
                Ok(()) => Err(error),
                Err(cleanup) => Err(RipuhError::Message(format!(
                    "unit update failed: {error}; restoration failed: {cleanup}"
                ))),
            };
        }
        Ok(())
    }

    /// Removes only the unit RIPUH expects for this validated application. If another
    /// actor replaced the file, refuse to delete it rather than taking ownership of an
    /// unrelated systemd definition.
    pub fn remove(&self, config: &AppConfig) -> Result<()> {
        let path = self.path_for(&config.name);
        let previous = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_error(&path, e)),
        };
        let expected = SystemdUnitRenderer::render(config);
        if previous != expected.as_bytes() {
            return Err(RipuhError::Validation(format!(
                "refusing to remove non-matching systemd unit '{}'",
                path.display()
            )));
        }

        fs::remove_file(&path).map_err(|e| io_error(&path, e))?;
        if let Err(error) = self.daemon_reload() {
            let _ = write_atomic(&path, &previous, 0o644);
            let _ = self.daemon_reload();
            return Err(error);
        }
        Ok(())
    }

    pub fn matches(&self, config: &AppConfig) -> Result<bool> {
        let path = self.path_for(&config.name);
        match fs::read_to_string(&path) {
            Ok(actual) => Ok(actual == SystemdUnitRenderer::render(config)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_error(&path, e)),
        }
    }

    fn daemon_reload(&self) -> Result<()> {
        let spec = CommandSpec::new("systemctl").arg("daemon-reload");
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}
