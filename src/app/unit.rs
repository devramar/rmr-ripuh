use crate::app::{AppConfig, AppName};
use crate::error::{io_error, Result, RipuhError};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::PathBuf;

pub struct SystemdUnitRenderer;

impl SystemdUnitRenderer {
    pub fn render(config: &AppConfig) -> String {
        let description = if config.description.is_empty() {
            config.name.to_string()
        } else {
            config.description.clone()
        };
        format!(
            "[Unit]\nDescription=RIPUH application: {description}\nAfter=network.target\n\n\
             [Service]\nType=simple\nUser={user}\nGroup={user}\nWorkingDirectory={working}\n\
             ExecStart={executable}\nEnvironmentFile={env}\nRestart=always\nRestartSec=5\n\
             NoNewPrivileges=true\nPrivateTmp=true\n\n[Install]\nWantedBy=multi-user.target\n",
            user = config.service_user.as_str(),
            working = config.working_directory().display(),
            executable = config.executable_path().display(),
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
