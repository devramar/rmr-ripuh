//! Immutable artifact deployment and release activation.

pub mod activation;
pub mod artifact;
pub mod engine;
pub mod health;
pub mod history;
pub mod release;
pub mod state;

pub use artifact::{
    ArtifactManifest, ArtifactName, ReleaseId, host_runtime, parse_checksum, read_checksum_file,
    sha256_file,
};
pub use engine::{
    AssumeHealthy, DeploymentContext, DeploymentEngine, DeploymentEvents, DeploymentOutcome,
    DeploymentPhase, HealthChecker, HealthResult, NoopDeploymentEvents,
};
pub use health::HttpHealthChecker;
pub use release::{ReleaseInfo, ReleaseStore};
pub use state::{AppRuntimeState, AppStateStore};
