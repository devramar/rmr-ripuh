mod client;
mod operations;

pub use client::{PrivilegedClient, PrivilegedServiceManager};
pub use operations::{ensure_running_as_root, PrivilegedOperations};
