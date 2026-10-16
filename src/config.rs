use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RipuhPaths {
    pub config_root: PathBuf,
    pub apps_dir: PathBuf,
    pub env_dir: PathBuf,
    pub apps_root: PathBuf,
    pub systemd_unit_dir: PathBuf,
    pub privileged_binary: PathBuf,
}

impl RipuhPaths {
    /// Production paths are intentionally fixed. `ripuh-priv` must never trust
    /// environment-controlled path overrides while running with elevated privileges.
    pub fn production() -> Self {
        let config_root = PathBuf::from("/etc/ripuh");
        Self {
            apps_dir: config_root.join("apps"),
            env_dir: config_root.join("env"),
            config_root,
            apps_root: PathBuf::from("/opt/ripuh/apps"),
            systemd_unit_dir: PathBuf::from("/etc/systemd/system"),
            privileged_binary: PathBuf::from("/usr/lib/ripuh/ripuh-priv"),
        }
    }

    /// Explicit constructor for tests and embedders. This is dependency injection,
    /// not an environment-variable escape hatch.
    pub fn isolated(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        let config_root = root.join("etc/ripuh");
        Self {
            apps_dir: config_root.join("apps"),
            env_dir: config_root.join("env"),
            config_root,
            apps_root: root.join("opt/ripuh/apps"),
            systemd_unit_dir: root.join("etc/systemd/system"),
            privileged_binary: root.join("usr/lib/ripuh/ripuh-priv"),
        }
    }
}
