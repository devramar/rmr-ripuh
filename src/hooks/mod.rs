//! Trusted host-side lifecycle extension points.
mod executor;
mod model;
mod registry;

pub use executor::{HookContext,HookDispatcher};
pub use model::{HookConfig,HookId,RawHookConfig,KNOWN_EVENTS};
pub use registry::HookRegistry;
