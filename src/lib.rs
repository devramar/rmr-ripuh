pub mod app;
pub mod cli;
pub mod config;
pub mod doctor;
pub mod deployment;
pub mod deploy_keys;
pub mod dev;
pub mod error;
pub mod hooks;
pub mod install;
pub mod platform;
pub mod privilege;
pub mod util;
pub mod updater;

pub use error::{Result, RipuhError};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub mod edge;
pub mod uninstall;
