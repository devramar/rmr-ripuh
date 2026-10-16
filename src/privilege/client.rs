use crate::app::{AppConfig, RawAppConfig};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError};
use crate::platform::{LogOptions, ServiceManager, ServiceStatus, SystemdServiceManager};
use crate::util::command::{CommandRunner, CommandSpec};
use std::path::PathBuf;

pub struct PrivilegedClient<'a, R: CommandRunner> {
    runner: &'a R,
    privileged_binary: PathBuf,
}

impl<'a, R: CommandRunner> PrivilegedClient<'a, R> {
    pub fn production(runner: &'a R, paths: &RipuhPaths) -> Self {
        // Production always targets the configured root-owned helper path. Never discover
        // a sibling executable relative to the operator-owned `ripuh` binary.
        Self {
            runner,
            privileged_binary: paths.privileged_binary.clone(),
        }
    }

    pub fn with_binary(runner: &'a R, binary: impl Into<PathBuf>) -> Self {
        Self { runner, privileged_binary: binary.into() }
    }

    pub fn install_app(&self, config: &RawAppConfig) -> Result<()> {
        let toml = toml::to_string_pretty(config)?;
        self.run_privileged(["app", "install"], Some(toml.into_bytes()))
    }

    pub fn remove_app(&self, app: &str) -> Result<()> {
        self.run_privileged(["app", "remove", app], None)
    }

    pub fn service_action(&self, action: &str, app: &str) -> Result<()> {
        match action {
            "start" | "stop" | "restart" | "enable" | "disable" => {}
            _ => return Err(RipuhError::Privilege(format!("unsupported service action '{action}'"))),
        }
        self.run_privileged(["service", action, app], None)
    }

    fn run_privileged<const N: usize>(&self, args: [&str; N], stdin: Option<Vec<u8>>) -> Result<()> {
        let root_spec = CommandSpec::new("id").arg("-u");
        let root_output = self.runner.run(&root_spec)?.ensure_success(&root_spec)?;
        let is_root = root_output.stdout_string() == "0";

        let mut spec = if is_root {
            CommandSpec::new(self.privileged_binary.as_os_str())
        } else {
            CommandSpec::new("sudo").arg("--").arg(self.privileged_binary.as_os_str())
        };
        spec = spec.args(args);
        if let Some(stdin) = stdin {
            spec = spec.stdin_bytes(stdin);
        }
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}

pub struct PrivilegedServiceManager<'a, R: CommandRunner> {
    direct: SystemdServiceManager<'a, R>,
    privileged: PrivilegedClient<'a, R>,
}

impl<'a, R: CommandRunner> PrivilegedServiceManager<'a, R> {
    pub fn production(runner: &'a R, paths: &RipuhPaths) -> Self {
        Self {
            direct: SystemdServiceManager::new(runner),
            privileged: PrivilegedClient::production(runner, paths),
        }
    }

    pub fn with_privileged_binary(runner: &'a R, binary: impl Into<PathBuf>) -> Self {
        Self {
            direct: SystemdServiceManager::new(runner),
            privileged: PrivilegedClient::with_binary(runner, binary),
        }
    }
}

impl<R: CommandRunner> ServiceManager for PrivilegedServiceManager<'_, R> {
    fn status(&self, app: &AppConfig) -> Result<ServiceStatus> { self.direct.status(app) }
    fn start(&self, app: &AppConfig) -> Result<()> { self.privileged.service_action("start", app.name.as_str()) }
    fn stop(&self, app: &AppConfig) -> Result<()> { self.privileged.service_action("stop", app.name.as_str()) }
    fn restart(&self, app: &AppConfig) -> Result<()> { self.privileged.service_action("restart", app.name.as_str()) }
    fn enable(&self, app: &AppConfig) -> Result<()> { self.privileged.service_action("enable", app.name.as_str()) }
    fn disable(&self, app: &AppConfig) -> Result<()> { self.privileged.service_action("disable", app.name.as_str()) }
    fn logs(&self, app: &AppConfig, options: &LogOptions) -> Result<()> { self.direct.logs(app, options) }
}
