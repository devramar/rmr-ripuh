//! Transactional Nginx route activation and Certbot certificate operations.

use super::module_state::{is_installed, load_auto_tls, require};
use super::nginx;
use super::{EdgeHost, EdgeRoute, EdgeRouteRegistry, RawEdgeRoute, TlsMode};
use crate::app::AppRegistry;
use crate::config::RipuhPaths;
use crate::error::{io_error, Result, RipuhError};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct EdgeStatus {
    pub nginx_installed: bool,
    pub auto_tls_installed: bool,
    pub routes: usize,
    pub nginx_active: bool,
}

pub struct EdgeManager<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
    routes: EdgeRouteRegistry,
}

impl<'a, R: CommandRunner> EdgeManager<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        let routes = EdgeRouteRegistry::new(paths.clone());
        Self {
            runner,
            paths,
            routes,
        }
    }

    pub fn status(&self) -> Result<EdgeStatus> {
        let active = CommandSpec::new("systemctl").args(["is-active", "--quiet", "nginx"]);
        let nginx_active = self
            .runner
            .run(&active)
            .map(|output| output.is_success())
            .unwrap_or(false);

        Ok(EdgeStatus {
            nginx_installed: is_installed(&self.paths, "nginx"),
            auto_tls_installed: is_installed(&self.paths, "auto-tls"),
            routes: self.routes.list()?.len(),
            nginx_active,
        })
    }

    pub fn list(&self) -> Result<Vec<EdgeRoute>> {
        self.routes.list()
    }

    pub fn show(&self, host: &EdgeHost) -> Result<EdgeRoute> {
        self.routes.load(host)
    }

    pub fn put(&self, raw: RawEdgeRoute, replace: bool) -> Result<EdgeRoute> {
        require(&self.paths, "nginx")?;
        let route = EdgeRoute::validate(raw)?;
        AppRegistry::new(self.paths.clone()).load(&route.app)?;
        if route.tls == TlsMode::Auto {
            require(&self.paths, "auto-tls")?;
        }

        let previous = if self.routes.exists(&route.host) {
            Some(self.routes.load(&route.host)?)
        } else {
            None
        };
        if previous.is_some() && !replace {
            return Err(RipuhError::Message(format!(
                "edge route '{}' already exists; pass --replace to update it",
                route.host
            )));
        }

        self.routes.save(&route)?;
        let activation = (|| -> Result<()> {
            self.apply()?;
            if route.tls == TlsMode::Auto && !nginx::certificate_exists(&self.paths, &route) {
                self.issue_certificate(&route)?;
                self.apply()?;
            }
            Ok(())
        })();

        if let Err(error) = activation {
            match previous {
                Some(old) => {
                    let _ = self.routes.save(&old);
                }
                None => {
                    let _ = self.routes.remove(&route.host);
                }
            }
            let _ = self.apply();
            return Err(error);
        }

        Ok(route)
    }

    pub fn remove(&self, host: &EdgeHost) -> Result<()> {
        require(&self.paths, "nginx")?;
        let previous = self.routes.load(host)?;
        self.routes.remove(host)?;
        if let Err(error) = self.apply() {
            let _ = self.routes.save(&previous);
            let _ = self.apply();
            return Err(error);
        }
        Ok(())
    }

    pub fn test(&self) -> Result<()> {
        require(&self.paths, "nginx")?;
        let spec = CommandSpec::new("nginx").arg("-t");
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    pub fn reload(&self) -> Result<()> {
        self.test()?;
        let spec = CommandSpec::new("systemctl").args(["reload", "nginx"]);
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    pub fn issue(&self, host: &EdgeHost) -> Result<()> {
        require(&self.paths, "auto-tls")?;
        let route = self.routes.load(host)?;
        if route.tls != TlsMode::Auto {
            return Err(RipuhError::Validation(format!(
                "edge route '{host}' is not configured for auto TLS"
            )));
        }

        // The HTTP route must be active before Certbot can complete an HTTP-01 challenge.
        self.apply()?;
        self.issue_certificate(&route)?;
        self.apply()
    }

    pub fn renew(&self, dry_run: bool) -> Result<()> {
        require(&self.paths, "auto-tls")?;
        let mut spec = CommandSpec::new("certbot").arg("renew");
        spec = if dry_run {
            spec.arg("--dry-run")
        } else {
            spec.arg("--quiet")
        };

        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        if !dry_run {
            self.apply()?;
        }
        Ok(())
    }

    /// Render, validate, and reload the complete RIPUH-owned Nginx generation.
    ///
    /// If validation or reload fails, restore the previous bytes and best-effort reload them. Route
    /// callers additionally restore the domain registry, keeping desired state and live config in
    /// agreement whenever recovery succeeds.
    pub fn apply(&self) -> Result<()> {
        require(&self.paths, "nginx")?;
        let routes = self.routes.list()?;
        let desired = nginx::render(&self.paths, &routes);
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
