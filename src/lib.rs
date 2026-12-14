//! Shared implementation for the RIPUH host and workstation products.
//!
//! The crate intentionally keeps operating-system integration explicit. Domain modules
//! validate identities and desired state; host mutation is routed through small platform
//! seams and the constrained Linux `ripuh-priv` or Windows broker boundary.

pub mod app;
pub mod cli;
pub mod config;
pub mod deploy_keys;
pub mod deployment;
pub mod dev;
pub mod doctor;
pub mod edge;
pub mod error;
pub mod hooks;
pub mod install;
pub mod platform;
pub mod privilege;
pub mod uninstall;
pub mod updater;
pub mod util;

pub use error::{Result, RipuhError};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
