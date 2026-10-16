//! Immutable artifact deployment and release activation.

pub mod artifact;
pub mod engine;
pub mod history;
pub mod health;
pub mod release;
pub mod state;

pub use artifact::{host_runtime, parse_checksum, read_checksum_file, sha256_file, ArtifactManifest, ArtifactName, ReleaseId};
pub use health::HttpHealthChecker;
pub use engine::{AssumeHealthy, DeploymentContext, DeploymentEngine, DeploymentEvents, DeploymentOutcome, DeploymentPhase, HealthChecker, HealthResult, NoopDeploymentEvents};
pub use release::{ReleaseInfo, ReleaseStore};
pub use state::{AppRuntimeState, AppStateStore};
