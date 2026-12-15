//! Unprivileged client for semantic operations exposed by the root-owned `ripuh-priv`.
//!
//! Only application identities and validated domain values cross this boundary. The helper
//! independently derives privileged resources such as systemd units and destination paths.

use crate::app::{AppConfig, RawAppConfig};
use crate::config::RipuhPaths;
use crate::deploy_keys::DeployIdentityName;
use crate::deployment::{ArtifactName, ReleaseId};
use crate::edge::{EdgeHost, RawEdgeRoute};
use crate::error::{Result, RipuhError};
use crate::platform::{LogOptions, ServiceManager, ServiceStatus, SystemdServiceManager};
use crate::util::command::{CommandInput, CommandOutput, CommandRunner, CommandSpec};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub struct PrivilegedClient<'a, R: CommandRunner> {
    runner: &'a R,
    privileged_binary: PathBuf,
}

impl<'a, R: CommandRunner> PrivilegedClient<'a, R> {
    pub fn production(runner: &'a R, paths: &RipuhPaths) -> Self {
        Self {
            runner,
            privileged_binary: paths.privileged_binary.clone(),
        }
    }

    pub fn with_binary(runner: &'a R, binary: impl Into<PathBuf>) -> Self {
        Self {
            runner,
            privileged_binary: binary.into(),
        }
    }

    pub fn configure_app(&self, config: &RawAppConfig) -> Result<()> {
        let text = toml::to_string_pretty(config)?;
        self.run_privileged(["app", "configure"], Some(CommandInput::Bytes(text.into_bytes())), true)?;
        Ok(())
    }

    pub fn install_app_with_environment(&self, config: &RawAppConfig, environment: String) -> Result<()> {
        let payload = crate::app::RegistrationWithEnvironment { config: config.clone(), environment };
        let bytes = serde_json::to_vec(&payload).map_err(|_| RipuhError::Message("could not encode registration request".into()))?;
        self.run_privileged(["app", "install-with-environment"], Some(CommandInput::Bytes(bytes)), true)?;
        Ok(())
    }

    pub fn install_app(&self, config: &RawAppConfig) -> Result<()> {
        let toml = toml::to_string_pretty(config)?;
        self.run_privileged(
            ["app", "install"],
            Some(CommandInput::Bytes(toml.into_bytes())),
            true,
        )?;
        Ok(())
    }

    pub fn read_environment(&self, app: &str) -> Result<crate::app::EnvironmentSnapshot> {
        let output = self.run_privileged(["app", "read-environment", app], None, false)?;
        serde_json::from_slice(&output.stdout).map_err(|_| RipuhError::Message("invalid private environment snapshot".into()))
    }

    pub fn replace_environment(&self, app: &str, request: &crate::app::EnvironmentReplacement) -> Result<()> {
        let bytes = serde_json::to_vec(request).map_err(|_| RipuhError::Message("could not encode private environment edit".into()))?;
        self.run_privileged(["app", "replace-environment", app], Some(CommandInput::Bytes(bytes)), true)?;
        Ok(())
    }

    pub fn remove_app(&self, app: &str) -> Result<()> {
        self.run_privileged(["app", "remove", app], None, true)?;
        Ok(())
    }

    pub fn service_action(&self, action: &str, app: &str) -> Result<()> {
        match action {
            "start" | "stop" | "restart" | "enable" | "disable" => {}
            _ => {
                return Err(RipuhError::Privilege(format!(
                    "unsupported service action '{action}'"
                )));
            }
        }

        self.run_privileged(["service", action, app], None, true)?;
        Ok(())
    }

    pub fn deploy_artifact(
        &self,
        app: &str,
        artifact: &ArtifactName,
        checksum: &str,
        archive: &Path,
    ) -> Result<()> {
        self.run_privileged(
            [
                OsString::from("deployment"),
                OsString::from("deploy"),
                OsString::from(app),
                OsString::from(artifact.base()),
                OsString::from(checksum),
            ],
            Some(CommandInput::File(archive.to_path_buf())),
            true,
        )?;
        Ok(())
    }

    pub fn rollback(&self, app: &str, release: Option<&ReleaseId>) -> Result<()> {
        let mut args = vec![
            OsString::from("deployment"),
            OsString::from("rollback"),
            OsString::from(app),
        ];
        if let Some(release) = release {
            args.push(OsString::from(release.as_str()));
        }

        self.run_privileged(args, None, true)?;
        Ok(())
    }

    pub fn set_version(&self, app: &str, release: &ReleaseId, restart_now: bool) -> Result<()> {
        let mut args = vec!["deployment", "set-version", app, release.as_str()];
        if restart_now { args.push("--restart-now"); }
        self.run_privileged(args, None, true)?;
        Ok(())
    }

    pub fn report_versions(&self, app: &str, list: bool) -> Result<()> {
        let mut args = vec!["deployment", "report-versions", app];
        if list { args.push("--list"); }
        self.run_privileged(args, None, true)?;
        Ok(())
    }

    pub fn prune(&self, app: &str) -> Result<()> {
        self.run_privileged(["deployment", "prune", app], None, true)?;
        Ok(())
    }

    pub fn deploy_key_add(&self, identity: &DeployIdentityName, key: Vec<u8>) -> Result<()> {
        self.run_privileged(
            ["deploy-key", "add", identity.as_str()],
            Some(CommandInput::Bytes(key)),
            true,
        )?;
        Ok(())
    }

    pub fn deploy_key_remove(&self, identity: &DeployIdentityName) -> Result<()> {
        self.run_privileged(["deploy-key", "remove", identity.as_str()], None, true)?;
        Ok(())
    }

    pub fn updater_process(&self) -> Result<()> {
        self.run_privileged(["updater", "process"], None, true)?;
        Ok(())
    }

    pub fn updater_status(&self) -> Result<()> {
        self.run_privileged(["updater", "status"], None, true)?;
        Ok(())
    }

    pub fn edge_route_put(&self, route: &RawEdgeRoute, replace: bool) -> Result<()> {
        let input = toml::to_string_pretty(route)?.into_bytes();
        let mut args = vec![
            OsString::from("edge"),
            OsString::from("route"),
            OsString::from("put"),
        ];
        if replace {
            args.push(OsString::from("--replace"));
        }

        self.run_privileged(args, Some(CommandInput::Bytes(input)), true)?;
        Ok(())
    }

    pub fn edge_route_remove(&self, host: &EdgeHost) -> Result<()> {
        self.run_privileged(["edge", "route", "remove", host.as_str()], None, true)?;
        Ok(())
    }

    pub fn edge_test(&self) -> Result<()> {
        self.run_privileged(["edge", "test"], None, true)?;
        Ok(())
    }

    pub fn edge_reload(&self) -> Result<()> {
        self.run_privileged(["edge", "reload"], None, true)?;
        Ok(())
    }

    pub fn edge_tls_issue(&self, host: &EdgeHost) -> Result<()> {
        self.run_privileged(["edge", "tls", "issue", host.as_str()], None, true)?;
        Ok(())
    }

    pub fn edge_tls_renew(&self, dry_run: bool) -> Result<()> {
        let args = if dry_run {
            vec!["edge", "tls", "renew", "--dry-run"]
        } else {
            vec!["edge", "tls", "renew"]
        };
        self.run_privileged(args, None, true)?;
        Ok(())
    }

    pub fn hook_operation<I, S>(
        &self,
        args: I,
        input: Option<Vec<u8>>,
        passthrough: bool,
    ) -> Result<CommandOutput>
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        let args = std::iter::once(OsString::from("hook")).chain(args.into_iter().map(Into::into));
        self.run_privileged(args, input.map(CommandInput::Bytes), passthrough)
    }

    fn run_privileged<I, S>(
        &self,
        args: I,
        input: Option<CommandInput>,
        passthrough: bool,
    ) -> Result<CommandOutput>
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        let root_spec = CommandSpec::new("id").arg("-u");
        let root_output = self.runner.run(&root_spec)?.ensure_success(&root_spec)?;
        let is_root = root_output.stdout_string() == "0";

        let mut spec = if is_root {
            CommandSpec::new(self.privileged_binary.as_os_str())
        } else {
            CommandSpec::new("sudo")
                .arg("--")
                .arg(self.privileged_binary.as_os_str())
        };
        spec = spec.args(args);

        if let Some(input) = input {
            spec = match input {
                CommandInput::Bytes(bytes) => spec.stdin_bytes(bytes),
                CommandInput::File(path) => spec.stdin_file(path),
            };
        }

        let output = if passthrough {
            self.runner.run_passthrough(&spec)?
        } else {
            self.runner.run(&spec)?
        };
        output.ensure_success(&spec)
    }
}

/// Read-only service operations use systemd directly; mutations cross `ripuh-priv`.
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
    fn status(&self, app: &AppConfig) -> Result<ServiceStatus> {
        self.direct.status(app)
    }

    fn invocation_id(&self, app: &AppConfig) -> Result<Option<String>> {
        self.direct.invocation_id(app)
    }

    fn observe_selected_invocation(&self, app: &AppConfig, selected: &ReleaseId) -> Result<Option<String>> {
        self.direct.observe_selected_invocation(app, selected)
    }

    fn start(&self, app: &AppConfig) -> Result<()> {
        self.privileged.service_action("start", app.name.as_str())
    }

    fn stop(&self, app: &AppConfig) -> Result<()> {
        self.privileged.service_action("stop", app.name.as_str())
    }

    fn restart(&self, app: &AppConfig) -> Result<()> {
        self.privileged.service_action("restart", app.name.as_str())
    }

    fn enable(&self, app: &AppConfig) -> Result<()> {
        self.privileged.service_action("enable", app.name.as_str())
    }

    fn disable(&self, app: &AppConfig) -> Result<()> {
        self.privileged.service_action("disable", app.name.as_str())
    }

    fn logs(&self, app: &AppConfig, options: &LogOptions) -> Result<()> {
        self.direct.logs(app, options)
    }
}
