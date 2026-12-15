//! Idempotent Ubuntu host bootstrap.
//!
//! `INSTALL` is intentionally only a shell entrypoint. Host mutation lives here so the
//! same validated, testable implementation is used by local installs and `ripuhdev init`.

mod system_files;
mod windows;

use crate::config::RipuhPaths;
use crate::deploy_keys::{DeployIdentityName, DeployKeyRegistry};
use crate::doctor::{CheckLevel, run_doctor};
use crate::edge::EdgeModuleInstaller;
use crate::error::{Result, RipuhError, io_error};
use crate::platform::{AptPackageManager, HostPlatform, PackageManager, UbuntuUserManager};
use crate::updater::{ssh, systemd};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct InstallOptions {
    pub deploy_authorized_key: Option<PathBuf>,
    pub deploy_identity: Option<String>,
    pub skip_system_upgrade: bool,
    pub non_interactive: bool,
    pub nginx: bool,
    pub auto_tls: bool,
    pub tls_email: Option<String>,
    pub cloudflare_credentials: Option<PathBuf>,
}

pub struct Installer<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
}

impl<'a, R: CommandRunner> Installer<'a, R> {
    pub fn production(runner: &'a R) -> Self {
        Self {
            runner,
            paths: RipuhPaths::production(),
        }
    }

    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }

    pub fn install(&self, options: &InstallOptions) -> Result<()> {
        if self.paths.platform == HostPlatform::Windows {
            return windows::WindowsInstaller::new(self.runner, self.paths.clone())
                .install(options);
        }
        self.install_linux(options)
    }

    fn install_linux(&self, options: &InstallOptions) -> Result<()> {
        self.ensure_root()?;
        self.validate_ubuntu()?;

        if options.cloudflare_credentials.is_some() && (options.nginx || options.auto_tls || options.tls_email.is_some()) {
            return Err(RipuhError::Validation("Cloudflare credentials conflict with Nginx/Certbot options".into()));
        }
        let tunnel = options.cloudflare_credentials.as_deref().map(crate::edge::read_tunnel_credentials).transpose()?;
        if tunnel.is_some() || options.nginx || options.auto_tls {
            let selected = crate::edge::load_provider_selection(&self.paths)?;
            let requested = if tunnel.is_some() { crate::edge::EdgeProviderKind::Cloudflare } else { crate::edge::EdgeProviderKind::Nginx };
            if selected != crate::edge::EdgeProviderKind::None && selected != requested {
                return Err(RipuhError::Validation("another edge provider is selected; unplug it first".into()));
            }
        }
        let packages = AptPackageManager::new(self.runner);
        let required = ["ca-certificates", "openssh-server", "sudo", "coreutils", "util-linux"];
        if options.skip_system_upgrade {
            packages.ensure_installed(&required)?;
        } else {
            packages.update()?;
            packages.upgrade()?;
            packages.install(&required)?;
        }

        self.install_binaries()?;
        let users = UbuntuUserManager::new(self.runner);
        users.ensure_named_system_user(ssh::DEPLOY_USER, "/usr/sbin/nologin")?;
        users.ensure_named_system_user(systemd::UPDATER_USER, "/usr/sbin/nologin")?;
        self.initialize_filesystem()?;
        EdgeModuleInstaller::new(self.runner, self.paths.clone()).migrate_selection()?;
        let registry = crate::app::AppRegistry::new(self.paths.clone());
        let units = crate::app::SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone());
        let _registry_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join("linux-apps.lock"))?;
        for app in registry.list()? {
            let _app_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{}.lock", app.name)))?;
            units.migrate_execution_tracking(&app)?;
        }
        drop(_registry_lock);

        if let Some(key) = &options.deploy_authorized_key {
            let identity = DeployIdentityName::parse(
                options
                    .deploy_identity
                    .clone()
                    .unwrap_or_else(|| "initial".to_owned()),
            )?;
            DeployKeyRegistry::new(self.paths.clone()).import_file(&identity, key)?;
        } else {
            self.migrate_legacy_deploy_keys()?;
        }

        self.install_sshd_policy()?;
        self.install_sudoers()?;
        self.install_updater_units()?;

        if options.nginx && !options.auto_tls {
            EdgeModuleInstaller::new(self.runner, self.paths.clone()).install_nginx()?;
        }
        if options.auto_tls {
            let email = options.tls_email.as_deref().ok_or_else(|| {
                RipuhError::Validation(
                    "--tls-email is required when --auto-tls is enabled".to_owned(),
                )
            })?;
            EdgeModuleInstaller::new(self.runner, self.paths.clone()).install_auto_tls(email)?;
        }

        if let Some(bytes) = tunnel {
            crate::edge::install_cloudflare(self.runner, &self.paths, &bytes)?;
        }
        self.print_doctor_report()?;
        if Path::new("/var/run/reboot-required").exists() {
            println!(
                "[WARN] Ubuntu reports that a reboot is required; RIPUH will never reboot automatically"
            );
        }
        Ok(())
    }

    pub fn install_nginx_module(&self) -> Result<()> {
        if self.paths.platform == HostPlatform::Windows {
            return Err(RipuhError::UnsupportedPlatform(
                "Windows edge installation is scheduled for W8".to_owned(),
            ));
        }
        self.ensure_root()?;
        self.validate_ubuntu()?;
        EdgeModuleInstaller::new(self.runner, self.paths.clone()).install_nginx()
    }

    /// Import a locally managed tunnel through the same root/Ubuntu boundary as Nginx.
    pub fn install_cloudflare_module(&self, source: &Path) -> Result<()> {
        crate::edge::EdgeProviderKind::Cloudflare.require_supported(self.paths.platform)?;
        self.ensure_root()?;
        self.validate_ubuntu()?;
        let bytes = crate::edge::read_tunnel_credentials(source)?;
        crate::edge::install_cloudflare(self.runner, &self.paths, &bytes)
    }

    pub fn install_auto_tls_module(&self, email: &str) -> Result<()> {
        if self.paths.platform == HostPlatform::Windows {
            return Err(RipuhError::UnsupportedPlatform(
                "Windows automatic TLS installation is scheduled for W8".to_owned(),
            ));
        }
        self.ensure_root()?;
        self.validate_ubuntu()?;
        EdgeModuleInstaller::new(self.runner, self.paths.clone()).install_auto_tls(email)
    }

    /// Unplug only the selected provider; desired routes remain on disk.
    pub fn uninstall_edge_module(&self, provider: Option<crate::edge::EdgeProviderKind>) -> Result<()> {
        self.ensure_root()?;
        self.validate_ubuntu()?;
        crate::edge::uninstall_provider(self.runner, &self.paths, provider)
    }

    fn ensure_root(&self) -> Result<()> {
        let spec = CommandSpec::new("id").arg("-u");
        let output = self.runner.run(&spec)?.ensure_success(&spec)?;
        if output.stdout_string() == "0" {
            Ok(())
        } else {
            Err(RipuhError::Privilege(
                "host installation must run as root; use ./INSTALL or sudo ripuh install"
                    .to_owned(),
            ))
        }
    }

    fn validate_ubuntu(&self) -> Result<()> {
        // Production behavior intentionally checks the real host rather than trusting a
        // caller-supplied platform override. Test constructors isolate filesystem state but
        // do not pretend a non-Ubuntu machine is a supported installation target.
        let text = fs::read_to_string("/etc/os-release")
            .map_err(|err| io_error("/etc/os-release", err))?;
        let id = os_release_value(&text, "ID").unwrap_or_default();
        if id != "ubuntu" {
            return Err(RipuhError::UnsupportedPlatform(format!(
                "RIPUH installer supports Ubuntu only; detected '{id}'"
            )));
        }
        Ok(())
    }

    fn install_binaries(&self) -> Result<()> {
        let current = std::env::current_exe()?;
        let helper = locate_companion_helper(&current, &self.paths)?;
        let launcher = current.with_file_name("ripuh-host");
        let launcher = if launcher.is_file() {
            launcher
        } else {
            self.paths.launcher_binary()
        };
        if !launcher.is_file() {
            return Err(RipuhError::Message(
                "ripuh-host is missing; use the complete Linux distribution".into(),
            ));
        }
        install_binary(&current, &self.paths.operator_binary)?;
        install_binary(&helper, &self.paths.privileged_binary)?;
        install_binary(&launcher, &self.paths.launcher_binary())
    }

    fn initialize_filesystem(&self) -> Result<()> {
        let directories = [
            (&self.paths.config_root, "root", "root", "0755"),
            (&self.paths.apps_dir, "root", "root", "0755"),
            (&self.paths.env_dir, "root", "root", "0750"),
            (&self.paths.hooks_dir, "root", "root", "0755"),
            (&self.paths.ssh_dir, "root", "root", "0755"),
            (&self.paths.deploy_keys_dir, "root", "root", "0755"),
            (&self.paths.modules_dir, "root", "root", "0755"),
            (&self.paths.edge_dir, "root", "root", "0755"),
            (&self.paths.edge_routes_dir, "root", "root", "0755"),
            (&self.paths.apps_root, "root", "root", "0755"),
            (&self.paths.state_root, "root", "root", "0755"),
            (&self.paths.state_dir, "root", "root", "0755"),
            (&self.paths.acme_webroot, "root", "root", "0755"),
            (&self.paths.staging_dir, "root", "root", "0700"),
            (&self.paths.history_dir, "root", "root", "0755"),
            (&self.paths.locks_dir, "root", "root", "0755"),
            (&self.paths.ingress_root, "root", "root", "0755"),
            (&self.paths.incoming_dir, "root", "root", "0755"),
            (
                &self.paths.incoming_payloads_dir,
                ssh::DEPLOY_USER,
                ssh::DEPLOY_USER,
                "0750",
            ),
            (
                &self.paths.incoming_ready_dir,
                ssh::DEPLOY_USER,
                ssh::DEPLOY_USER,
                "0750",
            ),
            (
                &self.paths.quarantine_dir,
                "root",
                systemd::UPDATER_USER,
                "0750",
            ),
        ];
        for (path, owner, group, mode) in directories {
            self.install_dir(path, owner, group, mode)?;
        }
        self.install_dir(&self.paths.linux_homes_root(), "root", "root", "0755")
    }

    fn install_dir(&self, path: &Path, owner: &str, group: &str, mode: &str) -> Result<()> {
        let spec = CommandSpec::new("install")
            .args(["-d", "-o", owner, "-g", group, "-m", mode])
            .arg(path.as_os_str());
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn migrate_legacy_deploy_keys(&self) -> Result<()> {
        let registry = DeployKeyRegistry::new(self.paths.clone());
        if !registry.list()?.is_empty() {
            return Ok(());
        }

        let legacy = self.paths.ssh_dir.join("deploy_authorized_keys");
        let text = match fs::read_to_string(&legacy) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(io_error(&legacy, err)),
        };
        let keys: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| line.strip_prefix("restrict ").unwrap_or(line).to_owned())
            .collect();

        for (index, key) in keys.into_iter().enumerate() {
            let name = if index == 0 {
                "legacy".to_owned()
            } else {
                format!("legacy-{}", index + 1)
            };
            registry.add_bytes(&DeployIdentityName::parse(name)?, key.as_bytes())?;
        }
        Ok(())
    }

    fn install_sshd_policy(&self) -> Result<()> {
        let authorized_keys = DeployKeyRegistry::new(self.paths.clone()).authorized_keys_path();
        let desired = ssh::render_sshd_dropin(&self.paths, &authorized_keys);
        let previous = fs::read(&self.paths.sshd_dropin_file).ok();
        install_with_validation(
            self.runner,
            &self.paths.sshd_dropin_file,
            desired.as_bytes(),
            0o644,
            CommandSpec::new("sshd").arg("-t"),
        )?;

        let reload = CommandSpec::new("systemctl").args(["reload", "ssh"]);
        let reload_result = self
            .runner
            .run(&reload)
            .and_then(|output| output.ensure_success(&reload).map(|_| ()));
        if let Err(error) = reload_result {
            restore_optional_file(&self.paths.sshd_dropin_file, previous.as_deref(), 0o644);
            let validate = CommandSpec::new("sshd").arg("-t");
            let _ = self
                .runner
                .run(&validate)
                .and_then(|output| output.ensure_success(&validate).map(|_| ()));
            let _ = self
                .runner
                .run(&reload)
                .and_then(|output| output.ensure_success(&reload).map(|_| ()));
            return Err(error);
        }
        Ok(())
    }

    fn install_sudoers(&self) -> Result<()> {
        let desired = system_files::render_sudoers(&self.paths);
        let parent = self
            .paths
            .sudoers_file
            .parent()
            .ok_or_else(|| RipuhError::Message("sudoers path has no parent".to_owned()))?;
        fs::create_dir_all(parent).map_err(|err| io_error(parent, err))?;

        let candidate = parent.join(".ripuh.candidate");
        write_atomic(&candidate, desired.as_bytes(), 0o440)?;
        let spec = CommandSpec::new("visudo")
            .args(["-cf"])
            .arg(candidate.as_os_str());
        let check = self
            .runner
            .run(&spec)
            .and_then(|output| output.ensure_success(&spec).map(|_| ()));
        if let Err(error) = check {
            let _ = fs::remove_file(&candidate);
            return Err(error);
        }
        fs::rename(&candidate, &self.paths.sudoers_file)
            .map_err(|err| io_error(&self.paths.sudoers_file, err))?;
        Ok(())
    }

    /// Replace both updater units as one recoverable operation.
    ///
    /// If daemon reload/activation fails, the previous files are restored before returning
    /// the error. This keeps an interrupted upgrade from stranding a half-new control plane.
    fn install_updater_units(&self) -> Result<()> {
        let path_unit = self.paths.systemd_unit_dir.join(systemd::UPDATER_PATH_UNIT);
        let service_unit = self
            .paths
            .systemd_unit_dir
            .join(systemd::UPDATER_SERVICE_UNIT);
        let previous_path = fs::read(&path_unit).ok();
        let previous_service = fs::read(&service_unit).ok();

        let install_result = (|| -> Result<()> {
            write_atomic(
                &path_unit,
                systemd::render_path_unit(&self.paths).as_bytes(),
                0o644,
            )?;
            write_atomic(
                &service_unit,
                systemd::render_service_unit(&self.paths).as_bytes(),
                0o644,
            )?;
            let reload = CommandSpec::new("systemctl").arg("daemon-reload");
            self.runner.run(&reload)?.ensure_success(&reload)?;
            let enable =
                CommandSpec::new("systemctl").args(["enable", "--now", systemd::UPDATER_PATH_UNIT]);
            self.runner.run(&enable)?.ensure_success(&enable)?;
            Ok(())
        })();

        if let Err(error) = install_result {
            restore_optional_file(&path_unit, previous_path.as_deref(), 0o644);
            restore_optional_file(&service_unit, previous_service.as_deref(), 0o644);
            let reload = CommandSpec::new("systemctl").arg("daemon-reload");
            let _ = self
                .runner
                .run(&reload)
                .and_then(|output| output.ensure_success(&reload).map(|_| ()));
            if previous_path.is_none() {
                let disable = CommandSpec::new("systemctl").args([
                    "disable",
                    "--now",
                    systemd::UPDATER_PATH_UNIT,
                ]);
                let _ = self
                    .runner
                    .run(&disable)
                    .and_then(|output| output.ensure_success(&disable).map(|_| ()));
            }
            return Err(error);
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
        if !report.healthy() {
            return Err(RipuhError::Message(
                "installation completed but `ripuh doctor` found errors".to_owned(),
            ));
        }
        Ok(())
    }
}

fn restore_optional_file(path: &Path, previous: Option<&[u8]>, mode: u32) {
    match previous {
        Some(bytes) => {
            let _ = write_atomic(path, bytes, mode);
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

pub(super) fn install_binary(source: &Path, target: &Path) -> Result<()> {
    if source == target {
        return Ok(());
    }
    if let (Some(source), Some(target)) = (source.canonicalize().ok(), target.canonicalize().ok()) {
        if source == target {
            return Ok(());
        }
    }

    let parent = target.parent().ok_or_else(|| {
        RipuhError::Message(format!("binary target has no parent: {}", target.display()))
    })?;
    fs::create_dir_all(parent).map_err(|err| io_error(parent, err))?;
    let bytes = fs::read(source).map_err(|err| io_error(source, err))?;
    write_atomic(target, &bytes, 0o755)
}

fn locate_companion_helper(current: &Path, paths: &RipuhPaths) -> Result<PathBuf> {
    if let Some(sibling) = current.parent().map(|parent| parent.join("ripuh-priv")) {
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if paths.privileged_binary.is_file() {
        return Ok(paths.privileged_binary.clone());
    }
    Err(RipuhError::Message(format!(
        "could not locate companion ripuh-priv next to '{}' or at '{}'",
        current.display(),
        paths.privileged_binary.display()
    )))
}

fn install_with_validation<R: CommandRunner>(
    runner: &R,
    path: &Path,
    bytes: &[u8],
    mode: u32,
    validation: CommandSpec,
) -> Result<()> {
    let previous = fs::read(path).ok();
    write_atomic(path, bytes, mode)?;
    let validation_result = runner
        .run(&validation)
        .and_then(|output| output.ensure_success(&validation).map(|_| ()));
    if let Err(error) = validation_result {
        restore_optional_file(path, previous.as_deref(), mode);
        return Err(error);
    }
    Ok(())
}

fn os_release_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (candidate, value) = line.split_once('=')?;
        (candidate == key).then(|| value.trim_matches('"'))
    })
}
