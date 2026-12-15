//! Application registry, validated configuration, lifecycle and launch resolution.

mod config;
mod environment;
mod manager;
mod registry;
pub mod runtime;
mod unit;

pub use config::{AppConfig, AppName, HealthConfig, RawAppConfig, RegistrationWithEnvironment, ServiceUser, ValidationPolicy, validate_environment_input};
pub use manager::{AppManager, AppStatus};
pub use environment::{EnvironmentSnapshot, EnvironmentReplacement};
pub use registry::AppRegistry;
pub use unit::{SystemdUnitRenderer, SystemdUnitStore};
