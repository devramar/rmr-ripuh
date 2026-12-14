//! Replacement-safe control-plane removal and explicit destructive purge.
//!
//! Plain uninstall preserves running application units and managed state so a new RIPUH version
//! can reconstruct its control plane around them. `--purge` is the explicit ownership boundary
//! for deleting RIPUH-managed workloads and data.

mod windows;

use crate::app::{AppRegistry, SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::edge::{CERTBOT_SERVICE, CERTBOT_TIMER, load_provider_selection, module_is_installed};
use crate::error::{Result, RipuhError, io_error};
use crate::platform::HostPlatform;
use crate::updater::{ssh, systemd};
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default)]
pub struct UninstallOptions {
    /// Remove managed apps/releases/config/state in addition to the RIPUH control plane.
    pub purge: bool,
}

pub struct Uninstaller<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
}

impl<'a, R: CommandRunner> Uninstaller<'a, R> {
    pub fn production(runner: &'a R) -> Self {
        Self {
            runner,
            paths: RipuhPaths::production(),
        }
    }

    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }

    pub fn uninstall(&self, options: UninstallOptions) -> Result<()> {
        if self.paths.platform == HostPlatform::Windows {
            return windows::uninstall(self.runner, &self.paths, options);
        }
        self.ensure_root()?;
        if options.purge {
            // Never destroy provider state that this version cannot safely remove.
            let selected = load_provider_selection(&self.paths)?;
            selected.require_supported(self.paths.platform)?;
            if selected == crate::edge::EdgeProviderKind::Cloudflare {
                return Err(RipuhError::Message("Cloudflare purge is not implemented until E1f; preserve connector state".into()));
            }
            self.purge_managed_workloads()?;
        }
        self.remove_control_plane(options.purge)?;
        if options.purge {
            self.purge_data()?;
        }

        let result = if options.purge {
            " and managed state purged"
        } else {
            "; app/config data preserved"
        };
        println!("RIPUH uninstalled{result}");
        Ok(())
    }

    fn ensure_root(&self) -> Result<()> {
        let spec = CommandSpec::new("id").arg("-u");
        let output = self.runner.run(&spec)?.ensure_success(&spec)?;
        if output.stdout_string() == "0" {
            Ok(())
        } else {
            Err(RipuhError::Privilege(
                "uninstall must run as root; use `sudo ripuh uninstall`".to_owned(),
            ))
        }
    }

    fn remove_control_plane(&self, purge: bool) -> Result<()> {
        let disable =
            CommandSpec::new("systemctl").args(["disable", "--now", "ripuh-updater.path"]);
        let _ = self.runner.run(&disable);
        for unit in ["ripuh-updater.path", "ripuh-updater.service"] {
            remove_if_exists(&self.paths.systemd_unit_dir.join(unit))?;
        }
        remove_if_exists(&self.paths.sudoers_file)?;
        // Replacement-safe uninstall keeps the upload account constrained while the
        // updater/helper binaries are temporarily absent. A new INSTALL can therefore
        // repair the control plane without opening a less-restricted SSH window.
        if purge {
            let had_sshd = self.paths.sshd_dropin_file.exists();
            remove_if_exists(&self.paths.sshd_dropin_file)?;
            if had_sshd {
                let validate = CommandSpec::new("sshd").arg("-t");
                self.runner.run(&validate)?.ensure_success(&validate)?;
                let reload = CommandSpec::new("systemctl").args(["reload", "ssh"]);
                self.runner.run(&reload)?.ensure_success(&reload)?;
            }
        }
        let reload = CommandSpec::new("systemctl").arg("daemon-reload");
        self.runner.run(&reload)?.ensure_success(&reload)?;

        // Unlink last: the current process can safely finish after its executable is removed.
        // Replacement uninstall leaves app units usable across restarts; only purge
        // removes the runtime launcher after stopping the managed services.
        if purge {
            remove_if_exists(&self.paths.launcher_binary())?;
        }
        remove_if_exists(&self.paths.privileged_binary)?;
        remove_if_exists(&self.paths.operator_binary)?;
        Ok(())
    }

    fn purge_managed_workloads(&self) -> Result<()> {
        let registry = AppRegistry::new(self.paths.clone());
        let units = SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone());
        for app in registry.list()? {
            let service_name = app.service_name();
            let stop =
                CommandSpec::new("systemctl").args(["disable", "--now", service_name.as_str()]);
            let _ = self.runner.run(&stop);
            units.remove(&app)?;
            let del = CommandSpec::new("userdel").args(["--", app.service_user.as_str()]);
            let _ = self.runner.run(&del);
        }

        if module_is_installed(&self.paths, "auto-tls") {
            let disable = CommandSpec::new("systemctl").args(["disable", "--now", CERTBOT_TIMER]);
            let _ = self.runner.run(&disable);
            remove_if_exists(&self.paths.systemd_unit_dir.join(CERTBOT_SERVICE))?;
            remove_if_exists(&self.paths.systemd_unit_dir.join(CERTBOT_TIMER))?;
            remove_if_exists(&self.paths.certbot_deploy_hook)?;
            let restore_distro =
                CommandSpec::new("systemctl").args(["enable", "--now", "certbot.timer"]);
            let _ = self.runner.run(&restore_distro);
        }
        if module_is_installed(&self.paths, "nginx") {
            remove_if_exists(&self.paths.nginx_config_file)?;
            let test = CommandSpec::new("nginx").arg("-t");
            if self
                .runner
                .run(&test)
                .map(|o| o.is_success())
                .unwrap_or(false)
            {
                let reload = CommandSpec::new("systemctl").args(["reload", "nginx"]);
                let _ = self.runner.run(&reload);
            }
        }
        let reload = CommandSpec::new("systemctl").arg("daemon-reload");
        let _ = self.runner.run(&reload);
        Ok(())
    }

    fn purge_data(&self) -> Result<()> {
        for path in [
            &self.paths.config_root,
            &self.paths.apps_root,
            &self.paths.state_root,
            &self.paths.ingress_root,
        ] {
            if path.exists() {
                fs::remove_dir_all(path).map_err(|error| io_error(path, error))?;
            }
        }
        for user in [ssh::DEPLOY_USER, systemd::UPDATER_USER] {
            let del = CommandSpec::new("userdel").args(["--", user]);
            let _ = self.runner.run(&del);
        }
        Ok(())
    }
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(path, e)),
    }
}
