//! Optional host routing and TLS integration; not required by core deployment.

mod install;
mod manager;
mod model;
mod module_state;
pub mod nginx;
mod nginx_provider;
mod provider;
mod registry;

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
pub use provider::{EdgeProvider, EdgeProviderStatus};
pub use registry::EdgeRouteRegistry;
