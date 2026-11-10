//! Windows W1 host bootstrap.
//!
//! This milestone installs only the platform foundation: the operator binary, trusted
//! ProgramData layout, and Windows OpenSSH Server. SCM app hosting and the privileged
//! `Ripuh.Host` broker deliberately arrive in W2/W3.

use super::{install_binary, InstallOptions};
use crate::config::RipuhPaths;
use crate::doctor::{run_doctor, CheckLevel};
use crate::error::{io_error, Result, RipuhError};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::Path;

const ADMIN_CHECK: &str = concat!(
    "$identity=[Security.Principal.WindowsIdentity]::GetCurrent(); ",
    "$principal=[Security.Principal.WindowsPrincipal]::new($identity); ",
    "if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) ",
    "{ exit 0 } else { exit 1 }",
);
const WINDOWS_BUILD: &str = "[Environment]::OSVersion.Version.Build";
const OPENSSH_INSTALL: &str = concat!(
    "$cap=Get-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0'; ",
    "if ($cap.State -ne 'Installed') { ",
    "Add-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' ",
    "-ErrorAction Stop | Out-Null }; ",
    "Set-Service -Name sshd -StartupType Automatic; Start-Service -Name sshd",
);

pub(super) struct WindowsInstaller<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
}

impl<'a, R: CommandRunner> WindowsInstaller<'a, R> {
    pub(super) fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }

    pub(super) fn install(&self, options: &InstallOptions) -> Result<()> {
        if options.deploy_authorized_key.is_some() || options.deploy_identity.is_some() {
            return Err(RipuhError::UnsupportedPlatform(
                "Windows deploy-account bootstrap is scheduled for W6; install W1 without deployment-key options"
                    .to_owned(),
            ));
        }
        if options.nginx || options.auto_tls || options.tls_email.is_some() {
            return Err(RipuhError::UnsupportedPlatform(
                "Windows edge/auto-tls installation is scheduled for W8".to_owned(),
            ));
        }

        self.ensure_administrator()?;
        self.validate_windows_floor()?;
        self.ensure_openssh_server()?;
        self.initialize_filesystem()?;
        self.install_operator_binary()?;
        self.print_doctor_report()
    }

    fn ensure_administrator(&self) -> Result<()> {
        let spec = powershell(ADMIN_CHECK);
        if self.runner.run(&spec)?.is_success() {
            Ok(())
        } else {
            Err(RipuhError::Privilege(
                "Windows host installation requires an elevated Administrator shell".to_owned(),
            ))
        }
    }

    fn validate_windows_floor(&self) -> Result<()> {
        let spec = powershell(WINDOWS_BUILD);
        let output = self.runner.run(&spec)?.ensure_success(&spec)?;
        let build = output.stdout_string().parse::<u32>().map_err(|_| {
            RipuhError::UnsupportedPlatform(format!(
                "unable to parse Windows build number from '{}'",
                output.stdout_string()
            ))
        })?;
        if build < 19044 {
            return Err(RipuhError::UnsupportedPlatform(format!(
                "Windows build {build} is below RIPUH's initial compatibility floor (19044 / Windows 10 LTSC 2021)"
            )));
        }
        Ok(())
    }

    fn ensure_openssh_server(&self) -> Result<()> {
        let spec = powershell(OPENSSH_INSTALL);
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn initialize_filesystem(&self) -> Result<()> {
        for path in [
            &self.paths.program_root,
            &self.paths.config_root,
            &self.paths.apps_dir,
            &self.paths.env_dir,
            &self.paths.hooks_dir,
            &self.paths.ssh_dir,
            &self.paths.deploy_keys_dir,
            &self.paths.modules_dir,
            &self.paths.edge_dir,
            &self.paths.edge_routes_dir,
            &self.paths.apps_root,
            &self.paths.state_root,
            &self.paths.state_dir,
            &self.paths.staging_dir,
            &self.paths.history_dir,
            &self.paths.locks_dir,
            &self.paths.logs_root,
            &self.paths.ingress_root,
            &self.paths.incoming_dir,
            &self.paths.incoming_payloads_dir,
            &self.paths.incoming_ready_dir,
            &self.paths.quarantine_dir,
        ] {
            fs::create_dir_all(path).map_err(|error| io_error(path, error))?;
        }

        // W1 establishes a conservative baseline. W4 tightens per-app/data ACLs once service
        // identities exist. SID forms avoid depending on localized group names.
        for path in [
            &self.paths.program_root,
            &self.paths.config_root,
            &self.paths.apps_root,
            &self.paths.state_root,
            &self.paths.logs_root,
            &self.paths.ingress_root,
        ] {
            self.protect_host_root(path)?;
        }
        Ok(())
    }

    fn protect_host_root(&self, path: &Path) -> Result<()> {
        let spec = CommandSpec::new("icacls.exe")
            .arg(path.as_os_str())
            .arg("/inheritance:r")
            .arg("/grant:r")
            .arg("*S-1-5-18:(OI)(CI)F")
            .arg("*S-1-5-32-544:(OI)(CI)F")
            .arg("*S-1-5-32-545:(OI)(CI)RX");
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn install_operator_binary(&self) -> Result<()> {
        let current = std::env::current_exe()?;
        install_binary(&current, &self.paths.operator_binary)?;

        if let Some(source_dir) = current.parent() {
            for name in ["INSTALL.ps1", "UNINSTALL.ps1"] {
                let source = source_dir.join(name);
                if source.is_file() {
                    let bytes = fs::read(&source).map_err(|error| io_error(&source, error))?;
                    write_atomic(&self.paths.program_root.join(name), &bytes, 0o644)?;
                }
            }
        }
        Ok(())
    }

    fn print_doctor_report(&self) -> Result<()> {
        let report = run_doctor(self.runner, &self.paths)?;
        for check in &report.checks {
            let level = match check.level {
                CheckLevel::Ok => "OK",
                CheckLevel::Warn => "WARN",
                CheckLevel::Error => "ERROR",
            };
            println!("[{level}] {}", check.message);
        }
        if report.healthy() {
            Ok(())
        } else {
            Err(RipuhError::Message(
                "Windows installation completed but `ripuh doctor` found errors".to_owned(),
            ))
        }
    }
}

pub(super) fn powershell(script: &str) -> CommandSpec {
    CommandSpec::new("powershell.exe").args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ])
}
