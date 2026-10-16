pub mod app;
pub mod cli;
pub mod config;
pub mod doctor;
pub mod error;
pub mod platform;
pub mod privilege;
pub mod util;

pub use error::{Result, RipuhError};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
