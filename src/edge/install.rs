use super::module_state::{is_installed, validate_email, write_auto_tls, write_marker};
use super::nginx;
use super::registry::EdgeRouteRegistry;
use crate::config::RipuhPaths;
use crate::error::{io_error, Result};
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
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self { Self { runner, paths } }

    pub fn install_nginx(&self) -> Result<()> {
        let packages = AptPackageManager::new(self.runner);
        packages.update()?;
        packages.install(&["nginx"])?;
        fs::create_dir_all(&self.paths.modules_dir).map_err(|e| io_error(&self.paths.modules_dir, e))?;
        fs::create_dir_all(&self.paths.edge_routes_dir).map_err(|e| io_error(&self.paths.edge_routes_dir, e))?;
        fs::create_dir_all(&self.paths.acme_webroot).map_err(|e| io_error(&self.paths.acme_webroot, e))?;
        let routes = EdgeRouteRegistry::new(self.paths.clone()).list()?;
        self.install_nginx_config(nginx::render(&self.paths, &routes).as_bytes())?;
        let enable = CommandSpec::new("systemctl").args(["enable", "--now", "nginx"]);
        self.runner.run(&enable)?.ensure_success(&enable)?;
        // `enable --now` starts a fresh install, but it does not reload an already-running
        // service during an idempotent repair. Reload explicitly so the tested RIPUH
        // generation becomes live in both cases.
        let reload = CommandSpec::new("systemctl").args(["reload", "nginx"]);
        self.runner.run(&reload)?.ensure_success(&reload)?;
        write_marker(&self.paths, "nginx")?;
        Ok(())
    }

    pub fn install_auto_tls(&self, email: &str) -> Result<()> {
        if !is_installed(&self.paths, "nginx") { self.install_nginx()?; }
        let packages = AptPackageManager::new(self.runner);
        packages.update()?;
        packages.install(&["certbot"])?;
        // Avoid competing renewal schedules while RIPUH owns automatic TLS. On purge,
        // the distro timer is re-enabled best-effort because the Certbot package is retained.
        let distro_timer = CommandSpec::new("systemctl").args(["disable", "--now", "certbot.timer"]);
        let _ = self.runner.run(&distro_timer);
        validate_email(email)?;
        fs::create_dir_all(&self.paths.acme_webroot).map_err(|e| io_error(&self.paths.acme_webroot, e))?;
        if let Some(parent) = self.paths.certbot_deploy_hook.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
        }
        write_atomic(&self.paths.certbot_deploy_hook, renewal_hook().as_bytes(), 0o755)?;

        let service_path = self.paths.systemd_unit_dir.join(CERTBOT_SERVICE);
        let timer_path = self.paths.systemd_unit_dir.join(CERTBOT_TIMER);
        write_atomic(&service_path, certbot_service().as_bytes(), 0o644)?;
        write_atomic(&timer_path, certbot_timer().as_bytes(), 0o644)?;
        let reload = CommandSpec::new("systemctl").arg("daemon-reload");
        self.runner.run(&reload)?.ensure_success(&reload)?;
        let enable = CommandSpec::new("systemctl").args(["enable", "--now", CERTBOT_TIMER]);
        self.runner.run(&enable)?.ensure_success(&enable)?;
        write_auto_tls(&self.paths, email)?;
        Ok(())
    }

    fn install_nginx_config(&self, desired: &[u8]) -> Result<()> {
        let previous = fs::read(&self.paths.nginx_config_file).ok();
        if let Some(parent) = self.paths.nginx_config_file.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
        }
        write_atomic(&self.paths.nginx_config_file, desired, 0o644)?;
        let test = CommandSpec::new("nginx").arg("-t");
        if let Err(error) = self.runner.run(&test).and_then(|o| o.ensure_success(&test).map(|_| ())) {
            restore(&self.paths.nginx_config_file, previous.as_deref());
            return Err(error);
        }
        Ok(())
    }
}

fn restore(path: &std::path::Path, previous: Option<&[u8]>) {
    match previous {
        Some(bytes) => { let _ = write_atomic(path, bytes, 0o644); }
        None => { let _ = fs::remove_file(path); }
    }
}

pub fn renewal_hook() -> String {
    "#!/bin/sh\nset -eu\nnginx -t\nsystemctl reload nginx\n".to_owned()
}

pub fn certbot_service() -> String {
    "[Unit]\nDescription=RIPUH Certbot renewal\nAfter=network-online.target nginx.service\nWants=network-online.target\n\n[Service]\nType=oneshot\nExecStart=/usr/bin/certbot renew --quiet\n".to_owned()
}

pub fn certbot_timer() -> String {
    format!("[Unit]\nDescription=RIPUH automatic TLS renewal timer\n\n[Timer]\nOnCalendar=*-*-* 00:00:00\nOnCalendar=*-*-* 12:00:00\nRandomizedDelaySec=3600\nPersistent=true\nUnit={CERTBOT_SERVICE}\n\n[Install]\nWantedBy=timers.target\n")
}
