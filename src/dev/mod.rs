//! Workstation-side RIPUH host profiles, deployment identities, bootstrap, and uploads.

mod credentials;
mod manager;
mod model;
mod paths;
mod registry;

pub use credentials::{create_admin_keypair, default_ssh_directory};
pub use manager::{AdminAccess, InitOptions, RemoteModules, RipuhDev};
pub use model::{AdminCredentials, Credentials, HostProfile, HostProfileName};
pub use paths::DevPaths;
pub use registry::HostRegistry;
