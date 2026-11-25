//! Host integration seams.
//!
//! Shared RIPUH domain code depends on these small contracts. Linux and Windows are free to
//! use their native primitives beneath them rather than forcing fake cross-platform parity.

pub mod host;
pub mod package_manager;
pub mod service_manager;
pub mod user_manager;
pub mod windows;

pub use host::HostPlatform;
pub use package_manager::{AptPackageManager, PackageManager};
pub use service_manager::{LogOptions, ServiceManager, ServiceStatus, SystemdServiceManager};
pub use user_manager::{UbuntuUserManager, UserManager};
