//! Workstation-side RIPUH host profiles, deployment identities, bootstrap, and uploads.

mod manager;
mod model;
mod paths;
mod registry;

pub use manager::{AdminAccess, InitOptions, RemoteModules, RipuhDev};
pub use model::{HostProfile, HostProfileName};
pub use paths::DevPaths;
pub use registry::HostRegistry;
