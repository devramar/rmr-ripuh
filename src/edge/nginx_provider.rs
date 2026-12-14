//! Linux Nginx and optional Certbot provider. Owns native commands and generated-file recovery.

use super::module_state::{is_installed, load_auto_tls, require};
use super::nginx;
use super::{EdgeProvider, EdgeProviderStatus, EdgeRoute, TlsMode};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::Path;

pub struct NginxProvider<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
}

impl<'a, R: CommandRunner> NginxProvider<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }
}

impl<R: CommandRunner> EdgeProvider for NginxProvider<'_, R> {
    fn status(&self) -> Result<EdgeProviderStatus> {
        let installed = is_installed(&self.paths, "nginx");
        let active = CommandSpec::new("systemctl").args(["is-active", "--quiet", "nginx"]);
        let active = installed && self.runner.run(&active).map(|output| output.is_success()).unwrap_or(false);
        Ok(EdgeProviderStatus {
            installed,
            active,
            local_tls_installed: is_installed(&self.paths, "auto-tls"),
        })
    }

    fn require_available(&self) -> Result<()> {
        require(&self.paths, "nginx")
    }

    fn validate_route(&self, route: &EdgeRoute) -> Result<()> {
        if route.tls == TlsMode::Auto {
            self.require_certificate_management()?;
        }
        Ok(())
    }

    fn require_certificate_management(&self) -> Result<()> {
        require(&self.paths, "auto-tls")
    }

    fn needs_certificate(&self, route: &EdgeRoute) -> bool {
        route.tls == TlsMode::Auto && !nginx::certificate_exists(&self.paths, route)
    }

    fn test(&self) -> Result<()> {
        require(&self.paths, "nginx")?;
        let spec = CommandSpec::new("nginx").arg("-t");
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn reload(&self) -> Result<()> {
        self.test()?;
        let spec = CommandSpec::new("systemctl").args(["reload", "nginx"]);
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn renew_certificates(&self, dry_run: bool) -> Result<()> {
        require(&self.paths, "auto-tls")?;
        let mut spec = CommandSpec::new("certbot").arg("renew");
        spec = if dry_run {
            spec.arg("--dry-run")
        } else {
            spec.arg("--quiet")
        };

        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    /// Render, validate, and reload the complete RIPUH-owned Nginx generation.
    ///
    /// If validation or reload fails, restore the previous bytes and best-effort reload them. Route
    /// callers additionally restore the domain registry, keeping desired state and live config in
    /// agreement whenever recovery succeeds.
    fn apply(&self, routes: &[EdgeRoute]) -> Result<()> {
        require(&self.paths, "nginx")?;
        let desired = nginx::render(&self.paths, routes);
        let previous = fs::read(&self.paths.nginx_config_file).ok();

        if let Some(parent) = self.paths.nginx_config_file.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
        }
        write_atomic(&self.paths.nginx_config_file, desired.as_bytes(), 0o644)?;

        let test = CommandSpec::new("nginx").arg("-t");
        let tested = self
            .runner
            .run(&test)
            .and_then(|output| output.ensure_success(&test).map(|_| ()));
        if let Err(error) = tested {
            restore(&self.paths.nginx_config_file, previous.as_deref());
            return Err(error);
        }

        let reload = CommandSpec::new("systemctl").args(["reload", "nginx"]);
        let reloaded = self
            .runner
            .run(&reload)
            .and_then(|output| output.ensure_success(&reload).map(|_| ()));
        if let Err(error) = reloaded {
            restore(&self.paths.nginx_config_file, previous.as_deref());
            let _ = self
                .runner
                .run(&test)
                .and_then(|output| output.ensure_success(&test).map(|_| ()));
            let _ = self
                .runner
                .run(&reload)
                .and_then(|output| output.ensure_success(&reload).map(|_| ()));
            return Err(error);
        }

        Ok(())
    }

    fn issue_certificate(&self, route: &EdgeRoute) -> Result<()> {
        let config = load_auto_tls(&self.paths)?;
        let spec = CommandSpec::new("certbot")
            .args([
                "certonly",
                "--webroot",
                "--non-interactive",
                "--agree-tos",
                "--keep-until-expiring",
            ])
            .arg("--webroot-path")
            .arg(self.paths.acme_webroot.as_os_str())
            .args([
                "--email",
                config.email.as_str(),
                "--cert-name",
                route.host.as_str(),
                "--domain",
                route.host.as_str(),
            ]);
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;

        if !nginx::certificate_exists(&self.paths, route) {
            return Err(RipuhError::Message(format!(
                "Certbot completed but certificate files for '{}' were not found",
                route.host
            )));
        }
        Ok(())
    }
}

fn restore(path: &Path, previous: Option<&[u8]>) {
    match previous {
        Some(bytes) => {
            let _ = write_atomic(path, bytes, 0o644);
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}
