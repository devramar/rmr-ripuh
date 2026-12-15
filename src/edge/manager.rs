//! Provider-independent route validation, persistence and activation transactions.

use super::{EdgeHost, EdgeProvider, EdgeProviderKind, EdgeProviderStatus, EdgeRoute, EdgeRouteRegistry, SelectedProvider, RawEdgeRoute, TlsMode};
use crate::app::AppRegistry;
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError};
use crate::util::command::CommandRunner;
use crate::util::lock::FileLock;

/// Selected provider plus native installation and service state. Legacy fields remain for CLI compatibility.
#[derive(Clone, Debug)]
pub struct EdgeStatus {
    pub provider: EdgeProviderKind,
    pub provider_installed: bool,
    pub provider_active: bool,
    pub nginx_installed: bool,
    pub auto_tls_installed: bool,
    pub routes: usize,
    pub nginx_active: bool,
}

/// Serialize operations affecting the host's entire generated route configuration.
pub(crate) fn edge_lock(paths: &RipuhPaths) -> Result<FileLock> {
    FileLock::acquire(paths.locks_dir.join("edge.lock"))
}

pub struct EdgeManager<P: EdgeProvider> {
    provider: P,
    paths: RipuhPaths,
    routes: EdgeRouteRegistry,
}

impl<'a, R: CommandRunner> EdgeManager<SelectedProvider<'a, R>> {
    /// Production operations dispatch through the persisted host selection.
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self::with_provider(SelectedProvider::new(runner, paths.clone()), paths)
    }

    pub fn status(&self) -> Result<EdgeStatus> {
        let (status, routes) = self.provider_status()?;
        let provider = self.provider.kind()?;
        Ok(EdgeStatus {
            provider,
            provider_installed: status.installed,
            provider_active: status.active,
            nginx_installed: provider == EdgeProviderKind::Nginx && status.installed,
            auto_tls_installed: status.local_tls_installed,
            routes,
            nginx_active: provider == EdgeProviderKind::Nginx && status.active,
        })
    }
}

impl<P: EdgeProvider> EdgeManager<P> {
    pub fn with_provider(provider: P, paths: RipuhPaths) -> Self {
        let routes = EdgeRouteRegistry::new(paths.clone());
        Self { provider, paths, routes }
    }

    pub fn provider_status(&self) -> Result<(EdgeProviderStatus, usize)> {
        Ok((self.provider.status()?, self.routes.list()?.len()))
    }

    pub fn list(&self) -> Result<Vec<EdgeRoute>> {
        self.routes.list()
    }

    pub fn show(&self, host: &EdgeHost) -> Result<EdgeRoute> {
        self.routes.load(host)
    }

    pub fn put(&self, raw: RawEdgeRoute, replace: bool) -> Result<EdgeRoute> {
        let _lock = edge_lock(&self.paths)?;
        let detached = super::selection::routes_detached(&self.paths)?
            && super::load_provider_selection(&self.paths)? == EdgeProviderKind::None;
        if !detached { self.provider.require_available()?; }
        let route = EdgeRoute::validate(raw)?;
        AppRegistry::new(self.paths.clone()).load(&route.app)?;
        if !detached { self.provider.validate_route(&route)?; }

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
        if detached { return Ok(route); }
        let activation = (|| -> Result<()> {
            self.apply_locked()?;
            if self.provider.needs_certificate(&route) {
                self.provider.issue_certificate(&route)?;
                self.apply_locked()?;
            }
            Ok(())
        })();

        if let Err(error) = activation {
            let registry = match previous {
                Some(old) => self.routes.save(&old),
                None => self.routes.remove(&route.host),
            };
            return Err(self.recover_activation(error, registry));
        }

        Ok(route)
    }

    pub fn remove(&self, host: &EdgeHost) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        let detached = super::selection::routes_detached(&self.paths)?
            && super::load_provider_selection(&self.paths)? == EdgeProviderKind::None;
        if detached { return self.routes.remove(host); }
        self.provider.require_available()?;
        let previous = self.routes.load(host)?;
        self.routes.remove(host)?;
        if let Err(error) = self.apply_locked() {
            return Err(self.recover_activation(error, self.routes.save(&previous)));
        }
        Ok(())
    }

    pub fn test(&self) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        self.provider.test()
    }

    pub fn reload(&self) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        self.provider.reload()
    }

    pub fn issue(&self, host: &EdgeHost) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        self.provider.require_certificate_management()?;
        let route = self.routes.load(host)?;
        if route.tls != TlsMode::Auto {
            return Err(RipuhError::Validation(format!(
                "edge route '{host}' is not configured for auto TLS"
            )));
        }

        // Some providers require the initial HTTP route to be live before issuing TLS.
        self.apply_locked()?;
        self.provider.issue_certificate(&route)?;
        self.apply_locked()
    }

    pub fn renew(&self, dry_run: bool) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        self.provider.require_certificate_management()?;
        self.provider.renew_certificates(dry_run)?;
        if !dry_run {
            self.apply_locked()?;
        }
        Ok(())
    }

    pub fn apply(&self) -> Result<()> {
        let _lock = edge_lock(&self.paths)?;
        self.apply_locked()
    }

    /// Do not reapply a registry that failed to restore. Report incomplete recovery
    /// explicitly so the operator knows that desired and native state may differ.
    fn recover_activation(&self, original: RipuhError, registry: Result<()>) -> RipuhError {
        match registry {
            Err(recovery) => RipuhError::Message(format!("edge activation failed: {original}; route registry restoration failed: {recovery}")),
            Ok(()) => match self.apply_locked() {
                Ok(()) => original,
                Err(recovery) => RipuhError::Message(format!("edge activation failed: {original}; provider restoration failed: {recovery}")),
            },
        }
    }

    /// Caller holds the edge lock across the complete registry transaction and recovery.
    fn apply_locked(&self) -> Result<()> {
        self.provider.require_available()?;
        self.provider.apply(&self.routes.list()?)
    }
}
