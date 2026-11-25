//! Common application launch contract. Neither launcher changes the service identity.
use crate::app::AppConfig;
use crate::deployment::ReleaseStore;
use crate::error::{Result, RipuhError};
use std::path::PathBuf;

pub struct LaunchTarget {
    pub directory: PathBuf,
    pub executable: PathBuf,
}

pub fn resolve(app: &AppConfig) -> Result<LaunchTarget> {
    let directory = ReleaseStore::launch_directory(app)?;
    let executable = directory.join(&app.entrypoint);
    crate::deployment::activation::check_ordinary(&executable)?;
    if !executable.is_file() {
        return Err(RipuhError::Validation(format!(
            "release entrypoint is missing: {}",
            executable.display()
        )));
    }
    Ok(LaunchTarget {
        directory,
        executable,
    })
}
