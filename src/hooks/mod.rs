//! Trusted host-side lifecycle extension points.
mod executor;
mod model;
mod registry;

pub use executor::{HookContext, HookDispatcher};
pub use model::{HookConfig, HookId, KNOWN_EVENTS, RawHookConfig};
pub use registry::HookRegistry;
