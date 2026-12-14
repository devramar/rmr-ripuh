//! Traffic delivery contract. The manager owns desired state; providers own native activation.

use super::EdgeRoute;
use crate::error::Result;

/// Observed infrastructure state, not a probe of any application endpoint.
#[derive(Clone, Debug)]
pub struct EdgeProviderStatus {
    pub installed: bool,
    pub active: bool,
    pub local_tls_installed: bool,
}

/// A provider receives validated routes, never raw user configuration or registry ownership.
/// Mutating calls are coordinated by the manager under its host-wide edge lock. Providers
/// must restore their previous generated configuration on a failed activation where possible.
/// Local certificate operations are optional: providers without them must reject explicit
/// certificate requests before mutation and return false from `needs_certificate`.
pub trait EdgeProvider {
    fn status(&self) -> Result<EdgeProviderStatus>;
    fn require_available(&self) -> Result<()>;
    fn validate_route(&self, route: &EdgeRoute) -> Result<()>;
    fn apply(&self, routes: &[EdgeRoute]) -> Result<()>;
    fn test(&self) -> Result<()>;
    fn reload(&self) -> Result<()>;
    fn require_certificate_management(&self) -> Result<()>;
    fn needs_certificate(&self, route: &EdgeRoute) -> bool;
    fn issue_certificate(&self, route: &EdgeRoute) -> Result<()>;
    fn renew_certificates(&self, dry_run: bool) -> Result<()>;
}

use super::{CloudflareProvider, EdgeProviderKind, NginxProvider, load_provider_selection};
use crate::config::RipuhPaths;
use crate::error::RipuhError;
use crate::util::command::CommandRunner;

/// Production dispatch. Resolve under the manager's mutation lock rather than
/// caching provider selection at CLI startup, before elevation or lock acquisition.
pub struct SelectedProvider<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
}

impl<'a, R: CommandRunner> SelectedProvider<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }

    pub fn kind(&self) -> Result<EdgeProviderKind> {
        let kind = load_provider_selection(&self.paths)?;
        kind.require_supported(self.paths.platform)?;
        Ok(kind)
    }

    fn backend(&self) -> Result<Box<dyn EdgeProvider + '_>> {
        match self.kind()? {
            EdgeProviderKind::Nginx => Ok(Box::new(NginxProvider::new(self.runner, self.paths.clone()))),
            EdgeProviderKind::Cloudflare => Ok(Box::new(CloudflareProvider::new(self.runner, self.paths.clone()))),
            EdgeProviderKind::None => Err(RipuhError::Message(
                "no edge provider selected; install an edge provider first".into()
            )),
            other => Err(RipuhError::UnsupportedPlatform(format!("edge provider '{other}' is not implemented"))),
        }
    }
}

impl<R: CommandRunner> EdgeProvider for SelectedProvider<'_, R> {
    fn status(&self) -> Result<EdgeProviderStatus> {
        if self.kind()? == EdgeProviderKind::None {
            return Ok(EdgeProviderStatus { installed: false, active: false, local_tls_installed: false });
        }
        self.backend()?.status()
    }
    fn require_available(&self) -> Result<()> { self.backend()?.require_available() }
    fn validate_route(&self, route: &EdgeRoute) -> Result<()> { self.backend()?.validate_route(route) }
    fn apply(&self, routes: &[EdgeRoute]) -> Result<()> {
        let backend = self.backend()?;
        for route in routes { backend.validate_route(route)?; }
        backend.apply(routes)
    }
    fn test(&self) -> Result<()> { self.backend()?.test() }
    fn reload(&self) -> Result<()> { self.backend()?.reload() }
    fn require_certificate_management(&self) -> Result<()> {
        let backend = self.backend()?;
        backend.require_available()?;
        backend.require_certificate_management()
    }
    fn needs_certificate(&self, route: &EdgeRoute) -> bool {
        self.backend().is_ok_and(|backend| backend.needs_certificate(route))
    }
    fn issue_certificate(&self, route: &EdgeRoute) -> Result<()> { self.backend()?.issue_certificate(route) }
    fn renew_certificates(&self, dry_run: bool) -> Result<()> { self.backend()?.renew_certificates(dry_run) }
}
