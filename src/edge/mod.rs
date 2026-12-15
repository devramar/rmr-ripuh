//! Optional host routing and TLS integration; not required by core deployment.

mod cloudflare;
mod detach;
mod install;
mod manager;
mod model;
mod module_state;
pub mod nginx;
mod nginx_provider;
mod provider;
mod registry;
mod selection;

pub use detach::uninstall_provider;
pub use cloudflare::{CLOUDFLARE_SERVICE, CloudflareProvider, cloudflare_unit, install_cloudflare, read_tunnel_credentials};
pub use install::{
    CERTBOT_SERVICE, CERTBOT_TIMER, EdgeModuleInstaller, certbot_service, certbot_timer,
    renewal_hook,
};
pub use manager::{EdgeManager, EdgeStatus};
pub use model::{EdgeHost, EdgeRoute, RawEdgeRoute, TlsMode};
pub use module_state::{
    is_installed as module_is_installed, load_auto_tls, require as require_module, validate_email,
};
pub use nginx_provider::NginxProvider;
pub use provider::{EdgeProvider, EdgeProviderStatus, SelectedProvider};
pub use selection::{EdgeProviderKind, load_provider_selection};
pub use registry::EdgeRouteRegistry;

pub(crate) use selection::routes_detached;
pub(crate) use manager::edge_lock;

pub(crate) use cloudflare::diagnose_cloudflare;
pub(crate) use selection::validate_retained_routes;
