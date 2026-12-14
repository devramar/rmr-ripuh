//! Workstation-side RIPUH host profiles, deployment identities, bootstrap, and uploads.

mod admin;
mod artifact;
mod bootstrap;
mod credentials;
mod editor;
mod manager;
mod model;
mod paths;
mod registry;

pub use artifact::{PreparedArtifact, UploadMetadata, prepare_upload, prepare_local_upload};
pub use admin::{AdminRequest, ApplicationRequest, EdgeRequest, validate_app_scope as validate_admin_app_scope};
pub use editor::ConfigDraft;
pub use bootstrap::{InitialAuth, authorise_admin_key, inspect_bootstrap_package, probe_bootstrap, verify_bootstrap_key, verify_bootstrap_sudo};
pub use credentials::{create_admin_keypair, default_ssh_directory};
pub use manager::{AdminAccess, InitOptions, RemoteModules, RipuhDev};
pub use model::{AdminCredentials, Credentials, HostProfile, HostProfileName};
pub use paths::DevPaths;
pub use registry::HostRegistry;
