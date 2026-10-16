//! Trusted filesystem layout for RIPUH-managed host state.
//!
//! Production paths are fixed here. Tests inject an isolated root explicitly rather than
//! teaching elevated code to trust environment-variable path overrides.

use std::path::{Path, PathBuf};

/// Trusted filesystem layout used by RIPUH.
///
/// Production paths are intentionally fixed. Tests inject an isolated root through
/// `RipuhPaths::isolated`; elevated code never reads path overrides from the environment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RipuhPaths {
    pub config_root: PathBuf,
    pub apps_dir: PathBuf,
    pub env_dir: PathBuf,
    pub hooks_dir: PathBuf,
    pub ssh_dir: PathBuf,
    pub deploy_keys_dir: PathBuf,
    pub modules_dir: PathBuf,
    pub edge_dir: PathBuf,
    pub edge_routes_dir: PathBuf,

    pub apps_root: PathBuf,

    pub state_root: PathBuf,
    pub state_dir: PathBuf,
    pub staging_dir: PathBuf,
    pub history_dir: PathBuf,
    pub locks_dir: PathBuf,
    pub acme_webroot: PathBuf,

    pub ingress_root: PathBuf,
    pub incoming_dir: PathBuf,
    pub incoming_payloads_dir: PathBuf,
    pub incoming_ready_dir: PathBuf,
    pub quarantine_dir: PathBuf,

    pub systemd_unit_dir: PathBuf,
    pub privileged_binary: PathBuf,
    pub operator_binary: PathBuf,
    pub sudoers_file: PathBuf,
    pub sshd_dropin_file: PathBuf,

    pub nginx_config_file: PathBuf,
    pub certbot_root: PathBuf,
    pub certbot_deploy_hook: PathBuf,
}

impl RipuhPaths {
    pub fn production() -> Self {
        Self::from_roots(
            PathBuf::from("/etc/ripuh"),
            PathBuf::from("/opt/ripuh/apps"),
            PathBuf::from("/var/lib/ripuh"),
            PathBuf::from("/srv/ripuh"),
            PathBuf::from("/etc/systemd/system"),
            PathBuf::from("/usr/lib/ripuh/ripuh-priv"),
            PathBuf::from("/usr/local/bin/ripuh"),
            PathBuf::from("/etc/sudoers.d/ripuh"),
            PathBuf::from("/etc/ssh/sshd_config.d/ripuh-deploy.conf"),
            PathBuf::from("/etc/nginx/conf.d/ripuh.conf"),
            PathBuf::from("/etc/letsencrypt"),
            PathBuf::from("/etc/letsencrypt/renewal-hooks/deploy/ripuh-nginx-reload"),
        )
    }

    /// Explicit constructor for tests and embedders. This is dependency injection,
    /// not an environment-variable escape hatch.
    pub fn isolated(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self::from_roots(
            root.join("etc/ripuh"),
            root.join("opt/ripuh/apps"),
            root.join("var/lib/ripuh"),
            root.join("srv/ripuh"),
            root.join("etc/systemd/system"),
            root.join("usr/lib/ripuh/ripuh-priv"),
            root.join("usr/local/bin/ripuh"),
            root.join("etc/sudoers.d/ripuh"),
            root.join("etc/ssh/sshd_config.d/ripuh-deploy.conf"),
            root.join("etc/nginx/conf.d/ripuh.conf"),
            root.join("etc/letsencrypt"),
            root.join("etc/letsencrypt/renewal-hooks/deploy/ripuh-nginx-reload"),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_roots(
        config_root: PathBuf,
        apps_root: PathBuf,
        state_root: PathBuf,
        ingress_root: PathBuf,
        systemd_unit_dir: PathBuf,
        privileged_binary: PathBuf,
        operator_binary: PathBuf,
        sudoers_file: PathBuf,
        sshd_dropin_file: PathBuf,
        nginx_config_file: PathBuf,
        certbot_root: PathBuf,
        certbot_deploy_hook: PathBuf,
    ) -> Self {
        let incoming_dir = ingress_root.join("incoming");
        Self {
            apps_dir: config_root.join("apps"),
            env_dir: config_root.join("env"),
            hooks_dir: config_root.join("hooks"),
            ssh_dir: config_root.join("ssh"),
            deploy_keys_dir: config_root.join("deploy_keys"),
            modules_dir: config_root.join("modules"),
            edge_routes_dir: config_root.join("edge/routes"),
            edge_dir: config_root.join("edge"),
            config_root,
            apps_root,
            state_dir: state_root.join("state"),
            staging_dir: state_root.join("staging"),
            history_dir: state_root.join("history"),
            locks_dir: state_root.join("locks"),
            acme_webroot: state_root.join("acme-webroot"),
            state_root,
            incoming_payloads_dir: incoming_dir.join("payloads"),
            incoming_ready_dir: incoming_dir.join("ready"),
            incoming_dir,
            quarantine_dir: ingress_root.join("quarantine"),
            ingress_root,
            systemd_unit_dir,
            privileged_binary,
            operator_binary,
            sudoers_file,
            sshd_dropin_file,
            nginx_config_file,
            certbot_root,
            certbot_deploy_hook,
        }
    }

    pub fn module_marker(&self, name: &str) -> PathBuf {
        self.modules_dir.join(format!("{name}.toml"))
    }
}
