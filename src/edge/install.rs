//! Optional Nginx and Certbot module installation.
//!
//! RIPUH owns only its generated proxy/renewal integration. The underlying apt packages
//! remain host resources and are deliberately not treated as disposable RIPUH state.

use super::manager::edge_lock;
use super::module_state::{is_installed, validate_email, write_auto_tls, write_marker};
use super::nginx;
use super::selection::{EdgeProviderKind, finish_attach, load_provider_selection, persist_selection, routes_detached, validate_retained_routes};
use super::registry::EdgeRouteRegistry;
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::platform::{AptPackageManager, PackageManager};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;

pub const CERTBOT_SERVICE: &str = "ripuh-certbot-renew.service";
pub const CERTBOT_TIMER: &str = "ripuh-certbot-renew.timer";

pub struct EdgeModuleInstaller<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
}

impl<'a, R: CommandRunner> EdgeModuleInstaller<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }

    /// Persist the legacy/default selection without changing routes or native services.
    pub fn migrate_selection(&self) -> Result<EdgeProviderKind> {
        let _lock = edge_lock(&self.paths)?;
        let provider = load_provider_selection(&self.paths)?;
        provider.require_supported(self.paths.platform)?;
        if !self.paths.edge_dir.join("provider.toml").exists() {
            persist_selection(&self.paths, provider)?;
        }
        Ok(provider)
    }

    fn require_nginx_selection(&self) -> Result<EdgeProviderKind> {
        EdgeProviderKind::Nginx.require_supported(self.paths.platform)?;
        let selected = load_provider_selection(&self.paths)?;
        if !matches!(selected, EdgeProviderKind::None | EdgeProviderKind::Nginx) {
            return Err(RipuhError::Validation(format!(
                "cannot install Nginx while edge provider '{selected}' is selected; unplug it first"
            )));
        }
        Ok(selected)
    }

    pub fn install_nginx(&self) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        self.install_nginx_locked(false)
    }

    fn install_nginx_locked(&self, preparing_tls: bool) -> Result<()> {
        let selected = self.require_nginx_selection()?;
        let routes = EdgeRouteRegistry::new(self.paths.clone()).list()?;
        let detached = routes_detached(&self.paths)?;
        if selected == EdgeProviderKind::None && !routes.is_empty() && !detached {
            return Err(RipuhError::Validation("unassigned edge routes require operator review before installing a provider".into()));
        }
        if detached { validate_retained_routes(&self.paths, &routes)?; }
        let has_auto_routes = routes.iter().any(|route| route.tls == super::TlsMode::Auto);
        // Reattachment must never silently downgrade a saved TLS route to HTTP.
        if detached && routes.iter().any(|route| route.tls == super::TlsMode::Auto && !nginx::certificate_exists(&self.paths, route)) {
            return Err(RipuhError::Validation("retained auto TLS routes need existing local certificates before Nginx reattachment; use Cloudflare or review the saved routes while detached".into()));
        }
        let awaiting_tls = has_auto_routes && !is_installed(&self.paths, "auto-tls");
        if awaiting_tls && !(preparing_tls && detached) {
            return Err(RipuhError::Validation("existing auto TLS routes require the auto-tls module; install Nginx with --tls-email".into()));
        }
        // During a combined Nginx/Certbot installation keep the saved routes dormant
        // until the certificate module is ready. Do not publish half a generation.
        let active_routes = if awaiting_tls { &[][..] } else { routes.as_slice() };
        let previous = super::detach::check_nginx_config(&self.paths)?;
        let packages = AptPackageManager::new(self.runner);
        packages.update()?;
        packages.install(&["nginx"])?;

        for directory in [
            &self.paths.modules_dir,
            &self.paths.edge_routes_dir,
            &self.paths.acme_webroot,
        ] {
            fs::create_dir_all(directory).map_err(|error| io_error(directory, error))?;
        }

        persist_selection(&self.paths, EdgeProviderKind::Nginx)?;
        self.install_nginx_config(nginx::render(&self.paths, active_routes).as_bytes())?;

        let activation = (|| -> Result<()> {
            let enable = CommandSpec::new("systemctl").args(["enable", "--now", "nginx"]);
            self.runner.run(&enable)?.ensure_success(&enable)?;
            // `enable --now` does not reload an already running service.
            let reload = CommandSpec::new("systemctl").args(["reload", "nginx"]);
            self.runner.run(&reload)?.ensure_success(&reload)?;
            Ok(())
        })();
        if let Err(error) = activation {
            restore(&self.paths.nginx_config_file, previous.as_deref());
            let _ = self.runner.run(&CommandSpec::new("systemctl").args(["reload", "nginx"]));
            return Err(error);
        }
        // Publish the installation marker only after successful native activation.
        write_marker(&self.paths, "nginx")?;
        if !awaiting_tls { finish_attach(&self.paths)?; }
        Ok(())
    }

    pub fn install_auto_tls(&self, email: &str) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        validate_email(email)?;
        self.require_nginx_selection()?;
        if !is_installed(&self.paths, "nginx") {
            self.install_nginx_locked(true)?;
        } else if !self.paths.edge_dir.join("provider.toml").exists() {
            persist_selection(&self.paths, EdgeProviderKind::Nginx)?;
        }

        let packages = AptPackageManager::new(self.runner);
        packages.update()?;
        packages.install(&["certbot"])?;

        // While auto-TLS is installed, RIPUH owns Certbot's renewal schedule. Purge
        // re-enables the distribution timer best-effort because the package is retained.
        let distro_timer =
            CommandSpec::new("systemctl").args(["disable", "--now", "certbot.timer"]);
        let _ = self.runner.run(&distro_timer);

        fs::create_dir_all(&self.paths.acme_webroot)
            .map_err(|error| io_error(&self.paths.acme_webroot, error))?;
        if let Some(parent) = self.paths.certbot_deploy_hook.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
        }
        write_atomic(
            &self.paths.certbot_deploy_hook,
            renewal_hook().as_bytes(),
            0o755,
        )?;

        let service_path = self.paths.systemd_unit_dir.join(CERTBOT_SERVICE);
        let timer_path = self.paths.systemd_unit_dir.join(CERTBOT_TIMER);
        write_atomic(&service_path, certbot_service().as_bytes(), 0o644)?;
        write_atomic(&timer_path, certbot_timer().as_bytes(), 0o644)?;

        let reload = CommandSpec::new("systemctl").arg("daemon-reload");
        self.runner.run(&reload)?.ensure_success(&reload)?;
        let enable = CommandSpec::new("systemctl").args(["enable", "--now", CERTBOT_TIMER]);
        self.runner.run(&enable)?.ensure_success(&enable)?;

        write_auto_tls(&self.paths, email)?;
        if routes_detached(&self.paths)? {
            // A pending detached generation was staged without routes. Apply only
            // after the Certbot module is available and validate the saved apps again.
            self.install_nginx_locked(false)?;
        }
        Ok(())
    }

    fn install_nginx_config(&self, desired: &[u8]) -> Result<()> {
        let previous = fs::read(&self.paths.nginx_config_file).ok();
        if let Some(parent) = self.paths.nginx_config_file.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
        }
        write_atomic(&self.paths.nginx_config_file, desired, 0o644)?;

        let test = CommandSpec::new("nginx").arg("-t");
        if let Err(error) = self
            .runner
            .run(&test)
            .and_then(|output| output.ensure_success(&test).map(|_| ()))
        {
            restore(&self.paths.nginx_config_file, previous.as_deref());
            return Err(error);
        }
        Ok(())
    }
}

fn restore(path: &std::path::Path, previous: Option<&[u8]>) {
    match previous {
        Some(bytes) => {
            let _ = write_atomic(path, bytes, 0o644);
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn renewal_hook() -> String {
    "#!/bin/sh\nset -eu\nnginx -t\nsystemctl reload nginx\n".to_owned()
}

pub fn certbot_service() -> String {
    "[Unit]\n\
     Description=RIPUH Certbot renewal\n\
     After=network-online.target nginx.service\n\
     Wants=network-online.target\n\n\
     [Service]\n\
     Type=oneshot\n\
     ExecStart=/usr/bin/certbot renew --quiet\n"
        .to_owned()
}

pub fn certbot_timer() -> String {
    format!(
        "[Unit]\n\
         Description=RIPUH automatic TLS renewal timer\n\n\
         [Timer]\n\
         OnCalendar=*-*-* 00:00:00\n\
         OnCalendar=*-*-* 12:00:00\n\
         RandomizedDelaySec=3600\n\
         Persistent=true\n\
         Unit={CERTBOT_SERVICE}\n\n\
         [Install]\n\
         WantedBy=timers.target\n"
    )
}
