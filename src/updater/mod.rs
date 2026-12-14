//! Automatic artifact ingress driven by completed `.ready` markers.
mod processor;
pub mod ssh;
pub mod systemd;

pub use processor::{UpdaterStatus, status};
