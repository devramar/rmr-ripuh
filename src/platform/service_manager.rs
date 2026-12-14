//! Service-control seam used by the host CLI, deployment engine, and tests.
//!
//! The 1.0 implementation intentionally shells out to stable `systemctl`/`journalctl`
//! interfaces through `CommandRunner` rather than hiding systemd behind a larger framework.

use crate::app::AppConfig;
use crate::error::Result;
use crate::util::command::{CommandRunner, CommandSpec};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceStatus {
    pub active_state: String,
    pub sub_state: String,
    pub unit_file_state: String,
    pub main_pid: Option<u32>,
}

impl ServiceStatus {
    pub fn display_state(&self) -> &str {
        if self.active_state.is_empty() {
            "unknown"
        } else {
            &self.active_state
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LogOptions {
    pub follow: bool,
    pub since: Option<String>,
    pub lines: Option<u32>,
}

pub trait ServiceManager {
    fn status(&self, app: &AppConfig) -> Result<ServiceStatus>;
    /// Native per-invocation identity where available; not used for privilege decisions.
    fn invocation_id(&self, _app: &AppConfig) -> Result<Option<String>> {
        Ok(None)
    }
    /// Capture identity of an invocation already in the selected release, before
    /// a deferred marker change. Unsupported platforms report no observation.
    fn observe_selected_invocation(
        &self,
        _app: &AppConfig,
        _selected: &crate::deployment::ReleaseId,
    ) -> Result<Option<String>> {
        Ok(None)
    }
    fn start(&self, app: &AppConfig) -> Result<()>;
    fn stop(&self, app: &AppConfig) -> Result<()>;
    fn restart(&self, app: &AppConfig) -> Result<()>;
    fn enable(&self, app: &AppConfig) -> Result<()>;
    fn disable(&self, app: &AppConfig) -> Result<()>;
    fn logs(&self, app: &AppConfig, options: &LogOptions) -> Result<()>;
}

pub struct SystemdServiceManager<'a, R: CommandRunner> {
    runner: &'a R,
}

impl<'a, R: CommandRunner> SystemdServiceManager<'a, R> {
    pub fn new(runner: &'a R) -> Self {
        Self { runner }
    }

    fn mutate(&self, action: &str, app: &AppConfig) -> Result<()> {
        let service = app.service_name();
        let spec = CommandSpec::new("systemctl").args([action, service.as_str()]);
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}

impl<R: CommandRunner> ServiceManager for SystemdServiceManager<'_, R> {
    fn status(&self, app: &AppConfig) -> Result<ServiceStatus> {
        let service = app.service_name();
        let spec = CommandSpec::new("systemctl").args([
            "show",
            service.as_str(),
            "--property=ActiveState",
            "--property=SubState",
            "--property=UnitFileState",
            "--property=MainPID",
            "--no-pager",
        ]);
        let output = self.runner.run(&spec)?;
        if !output.is_success() {
            return Ok(ServiceStatus {
                active_state: "not-found".to_owned(),
                sub_state: String::new(),
                unit_file_state: "not-found".to_owned(),
                main_pid: None,
            });
        }

        let mut status = ServiceStatus {
            active_state: String::new(),
            sub_state: String::new(),
            unit_file_state: String::new(),
            main_pid: None,
        };
        for line in output.stdout_string().lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "ActiveState" => status.active_state = value.to_owned(),
                "SubState" => status.sub_state = value.to_owned(),
                "UnitFileState" => status.unit_file_state = value.to_owned(),
                "MainPID" => status.main_pid = value.parse::<u32>().ok().filter(|pid| *pid != 0),
                _ => {}
            }
        }
        Ok(status)
    }

    fn invocation_id(&self, app: &AppConfig) -> Result<Option<String>> {
        let service = app.service_name();
        let spec = CommandSpec::new("systemctl").args([
            "show",
            service.as_str(),
            "--property=InvocationID",
            "--value",
            "--no-pager",
        ]);
        let output = self.runner.run(&spec)?.ensure_success(&spec)?;
        let value = output.stdout_string();
        Ok((value.len() == 32
            && value.bytes().all(|b| b.is_ascii_hexdigit())
            && value.bytes().any(|b| b != b'0'))
        .then_some(value))
    }

    #[cfg(target_os = "linux")]
    fn observe_selected_invocation(
        &self,
        app: &AppConfig,
        selected: &crate::deployment::ReleaseId,
    ) -> Result<Option<String>> {
        let Some(invocation) = self.invocation_id(app)? else {
            return Ok(None);
        };
        let status = self.status(app)?;
        let Some(pid) = status.main_pid.filter(|_| status.active_state == "active") else {
            return Ok(None);
        };
        // Type=simple may report active before the launcher has resolved the
        // marker. Only infer an old invocation if it was already in the release.
        let expected = crate::deployment::ReleaseStore::release_path(app, selected);
        if std::fs::read_link(format!("/proc/{pid}/cwd")).ok().as_ref() != Some(&expected) {
            return Ok(None);
        }
        if self.invocation_id(app)?.as_ref() != Some(&invocation) {
            return Ok(None);
        }
        Ok(Some(invocation))
    }

    fn start(&self, app: &AppConfig) -> Result<()> {
        self.mutate("start", app)
    }

    fn stop(&self, app: &AppConfig) -> Result<()> {
        self.mutate("stop", app)
    }

    fn restart(&self, app: &AppConfig) -> Result<()> {
        self.mutate("restart", app)
    }

    fn enable(&self, app: &AppConfig) -> Result<()> {
        self.mutate("enable", app)
    }

    fn disable(&self, app: &AppConfig) -> Result<()> {
        self.mutate("disable", app)
    }

    fn logs(&self, app: &AppConfig, options: &LogOptions) -> Result<()> {
        let service = app.service_name();
        let mut spec = CommandSpec::new("journalctl").args(["-u", service.as_str()]);
        if options.follow {
            spec = spec.arg("--follow");
        } else {
            spec = spec.arg("--no-pager");
        }
        if let Some(since) = &options.since {
            spec = spec.args(["--since", since.as_str()]);
        }
        if let Some(lines) = options.lines {
            spec = spec.arg("-n").arg(lines.to_string());
        }
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}
