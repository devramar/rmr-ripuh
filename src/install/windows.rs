//! Windows host bootstrap.
//!
//! W3 installs the operator, SCM application host and persistent privileged broker.

use super::{InstallOptions, install_binary};
use crate::config::RipuhPaths;
use crate::doctor::{CheckLevel, run_doctor};
use crate::error::{Result, RipuhError, io_error};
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
                "Windows deploy-account bootstrap is scheduled for W6; install without deployment-key options"
                    .to_owned(),
            ));
        }
        if options.nginx || options.auto_tls || options.tls_email.is_some() || options.cloudflare_credentials.is_some() {
            return Err(RipuhError::UnsupportedPlatform(
                "Windows edge/auto-tls installation is scheduled for W8".to_owned(),
            ));
        }

        self.ensure_administrator()?;
        self.validate_windows_floor()?;
        #[cfg(windows)]
        if self.paths == RipuhPaths::production() {
            use crate::platform::{ServiceManager, windows::scm::WindowsServiceManager};
            let manager = WindowsServiceManager::new(&self.paths);
            for app in crate::app::AppRegistry::new(self.paths.clone()).list()? {
                let status = manager.status(&app)?;
                if !matches!(
                    status.active_state.as_str(),
                    "inactive" | "not-found" | "failed"
                ) {
                    return Err(RipuhError::Message(format!(
                        "stop {} before reinstalling the Windows service host",
                        app.name
                    )));
                }
            }
        }
        #[cfg(windows)]
        if self.paths == RipuhPaths::production() {
            crate::platform::windows::broker::stop_for_maintenance(&self.paths)?;
            // Check again after the broker drains outstanding requests; a concurrent
            // operator may have started or registered an app during the first check.
            use crate::platform::{ServiceManager, windows::scm::WindowsServiceManager};
            let manager = WindowsServiceManager::new(&self.paths);
            for app in crate::app::AppRegistry::new(self.paths.clone()).list()? {
                let status = manager.status(&app)?;
                if !matches!(
                    status.active_state.as_str(),
                    "inactive" | "not-found" | "failed"
                ) {
                    return Err(RipuhError::Message(format!(
                        "stop {} using Windows Services before retrying installation; the broker is stopped for maintenance",
                        app.name
                    )));
                }
            }
        }
        self.ensure_openssh_server()?;
        self.initialize_filesystem()?;
        self.install_operator_binary()?;
        #[cfg(windows)]
        if self.paths == RipuhPaths::production() {
            crate::platform::windows::broker::install(&self.paths)?;
        }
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
        let host_root = self
            .paths
            .config_root
            .parent()
            .ok_or_else(|| RipuhError::Message("Windows config root has no parent".into()))?;
        // Protect the parent before creating descendants. Per-application release roots and
        // private manual staging receive narrower W4 ACLs.
        for path in [
            host_root,
            &self.paths.program_root,
            &self.paths.config_root,
            &self.paths.apps_root,
            &self.paths.state_root,
            &self.paths.logs_root,
            &self.paths.ingress_root,
            &self.paths.env_dir,
        ] {
            #[cfg(windows)]
            crate::platform::windows::administration::ordinary_path(path)?;
            fs::create_dir_all(path).map_err(|error| io_error(path, error))?;
            self.protect_host_root(path, path == self.paths.env_dir.as_path())?;
        }
        for path in [
            &self.paths.apps_dir,
            &self.paths.hooks_dir,
            &self.paths.ssh_dir,
            &self.paths.deploy_keys_dir,
            &self.paths.modules_dir,
            &self.paths.edge_dir,
            &self.paths.edge_routes_dir,
            &self.paths.state_dir,
            &self.paths.staging_dir,
            &self.paths.history_dir,
            &self.paths.locks_dir,
            &self.paths.incoming_dir,
            &self.paths.incoming_payloads_dir,
            &self.paths.incoming_ready_dir,
            &self.paths.quarantine_dir,
        ] {
            #[cfg(windows)]
            crate::platform::windows::administration::ordinary_path(path)?;
            fs::create_dir_all(path).map_err(|error| io_error(path, error))?;
        }
        // The manual deployment spool is written by elevated operators only; the broker
        // never opens a caller-selected path as SYSTEM.
        let manual = self.paths.staging_dir.join("manual");
        #[cfg(windows)]
        crate::platform::windows::administration::ordinary_path(&manual)?;
        fs::create_dir_all(&manual)?;
        self.protect_root(&manual, "")?;
        Ok(())
    }

    fn protect_host_root(&self, path: &Path, private_env: bool) -> Result<()> {
        // Replace the DACL rather than preserving any explicit grants on an existing root.
        // The environment directory permits traversal, but its files inherit only admin/SYSTEM
        // access. Registration grants the individual service identity access to its own file.
        let read = if private_env {
            "(A;;0x1200a9;;;S-1-5-80-0)"
        } else {
            "(A;OICI;0x1200a9;;;BU)(A;OICI;0x1200a9;;;S-1-5-80-0)"
        };
        self.protect_root(path, read)
    }

    fn protect_root(&self, path: &Path, read: &str) -> Result<()> {
        let sddl = format!("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA){read}");
        let literal = path.to_string_lossy().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference='Stop'; $p='{literal}'; \
             $acl=[System.Security.AccessControl.DirectorySecurity]::new(); \
             $acl.SetSecurityDescriptorSddlForm('{sddl}'); \
             Set-Acl -LiteralPath $p -AclObject $acl"
        );
        let spec = powershell(&script);
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn install_operator_binary(&self) -> Result<()> {
        let current = std::env::current_exe()?;
        let host_target = self.paths.program_root.join("ripuh-host.exe");
        let host_source = current.with_file_name("ripuh-host.exe");
        if host_source.is_file() {
            install_binary(&host_source, &host_target)?;
        } else if !host_target.is_file() {
            return Err(RipuhError::Message(
                "ripuh-host.exe is missing; use the complete Windows distribution".into(),
            ));
        }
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
    let executable = if cfg!(windows) {
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
    } else {
        "powershell.exe"
    };
    CommandSpec::new(executable).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ])
}
