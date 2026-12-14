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
    fn status(&self) -> EdgeProviderStatus;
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
