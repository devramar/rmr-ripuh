//! Linux semantic elevation boundary; Windows uses its native broker instead.

mod client;
mod operations;

pub use client::{PrivilegedClient, PrivilegedServiceManager};
pub use operations::{PrivilegedOperations, ensure_running_as_root};
