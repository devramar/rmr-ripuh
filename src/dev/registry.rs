//! Persistent workstation host profiles.

use super::model::{HostProfile, HostProfileName};
use super::paths::DevPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use std::fs;

#[derive(Clone)]
pub struct HostRegistry {
    paths: DevPaths,
}

impl HostRegistry {
    pub fn new(paths: DevPaths) -> Self {
        Self { paths }
    }

    pub fn save(&self, profile: &HostProfile) -> Result<()> {
        profile.validate()?;
        self.paths.ensure()?;
        let name = HostProfileName::parse(profile.name.clone())?;
        let path = self.paths.host_file(&name);
        write_atomic(&path, toml::to_string_pretty(profile)?.as_bytes(), 0o600)?;
        #[cfg(windows)]
        super::paths::secure_file(&path)?;
        Ok(())
    }

    pub fn load(&self, name: &HostProfileName) -> Result<HostProfile> {
        let path = self.paths.host_file(name);
        let text = fs::read_to_string(&path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                RipuhError::Message(format!("ripuhdev host profile '{name}' does not exist"))
            } else {
                io_error(&path, err)
            }
        })?;
        let profile: HostProfile = toml::from_str(&text)?;
        profile.validate()?;
        if profile.name != name.as_str() {
            return Err(RipuhError::Validation(format!(
                "host profile filename/name mismatch for '{name}'"
            )));
        }
        Ok(profile)
    }

    pub fn remove(&self, name: &HostProfileName) -> Result<()> {
        let path = self.paths.host_file(name);
        fs::remove_file(&path).map_err(|err| io_error(&path, err))
    }

    pub fn list(&self) -> Result<Vec<HostProfile>> {
        let mut profiles = Vec::new();
        let entries = match fs::read_dir(&self.paths.hosts_dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(profiles),
            Err(err) => return Err(io_error(&self.paths.hosts_dir, err)),
        };

        for entry in entries {
            let path = entry
                .map_err(|err| io_error(&self.paths.hosts_dir, err))?
                .path();
            if path.extension().and_then(|value| value.to_str()) != Some("toml") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|value| value.to_str())
                .ok_or_else(|| {
                    RipuhError::Validation(format!("invalid profile filename: {}", path.display()))
                })?;
            profiles.push(self.load(&HostProfileName::parse(stem.to_owned())?)?);
        }

        profiles.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(profiles)
    }
}
