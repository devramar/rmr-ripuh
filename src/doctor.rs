use crate::app::{AppRegistry, SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::error::Result;
use crate::util::command::CommandRunner;
use crate::util::executable::find_on_path;
use std::fs;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckLevel { Ok, Warn, Error }

#[derive(Clone, Debug)]
pub struct DoctorCheck {
    pub level: CheckLevel,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn healthy(&self) -> bool {
        !self.checks.iter().any(|c| c.level == CheckLevel::Error)
    }
}

pub fn run_doctor<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<DoctorReport> {
    let mut checks = Vec::new();

    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let id = os_release
        .lines()
        .find_map(|line| line.strip_prefix("ID="))
        .map(|v| v.trim_matches('"'))
        .unwrap_or("unknown");
    if id == "ubuntu" {
        checks.push(ok("Ubuntu host detected"));
    } else {
        checks.push(warn(format!("host OS is '{id}'; RIPUH 1.0 targets Ubuntu")));
    }

    for command in ["systemctl", "journalctl", "id"] {
        if find_on_path(command).is_some() {
            checks.push(ok(format!("required command '{command}' is available")));
        } else {
            checks.push(error(format!("required command '{command}' was not found on PATH")));
        }
    }

    if paths.apps_dir.exists() {
        checks.push(ok(format!("application registry exists: {}", paths.apps_dir.display())));
    } else {
        checks.push(warn(format!("application registry does not exist yet: {}", paths.apps_dir.display())));
    }

    let registry = AppRegistry::new(paths.clone());
    match registry.list() {
        Ok(apps) => {
            checks.push(ok(format!("{} registered application(s) validated", apps.len())));
            let units = SystemdUnitStore::new(runner, paths.systemd_unit_dir.clone());
            for app in apps {
                match units.matches(&app) {
                    Ok(true) => checks.push(ok(format!("{} systemd unit matches generated config", app.name))),
                    Ok(false) => checks.push(warn(format!("{} systemd unit is missing or differs from generated config", app.name))),
                    Err(e) => checks.push(error(format!("{} systemd unit check failed: {e}", app.name))),
                }
            }
        }
        Err(e) => checks.push(error(format!("application registry validation failed: {e}"))),
    }

    Ok(DoctorReport { checks })
}

fn ok(message: impl Into<String>) -> DoctorCheck { DoctorCheck { level: CheckLevel::Ok, message: message.into() } }
fn warn(message: impl Into<String>) -> DoctorCheck { DoctorCheck { level: CheckLevel::Warn, message: message.into() } }
fn error(message: impl Into<String>) -> DoctorCheck { DoctorCheck { level: CheckLevel::Error, message: message.into() } }
