//! Trusted filesystem layout for RIPUH-managed host state.
//!
//! Production paths are fixed here. Tests inject an isolated root explicitly rather than
//! teaching elevated code to trust environment-variable path overrides.

use crate::platform::HostPlatform;
use std::path::{Path, PathBuf};

/// Trusted filesystem layout used by RIPUH.
///
/// Common domain paths have the same meaning on every host. A small set of platform-native
/// paths remains present during the Windows port so existing Linux modules stay stable while
/// their Windows replacements are introduced milestone-by-milestone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RipuhPaths {
    pub platform: HostPlatform,
    pub program_root: PathBuf,
    pub logs_root: PathBuf,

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

    // Linux platform paths. Windows W0/W1 does not consume these; later Windows milestones
    // replace the corresponding service/privilege/edge implementations rather than reusing them.
    pub systemd_unit_dir: PathBuf,
    pub privileged_binary: PathBuf,
    pub sudoers_file: PathBuf,
    pub sshd_dropin_file: PathBuf,
    pub nginx_config_file: PathBuf,
    pub certbot_root: PathBuf,
    pub certbot_deploy_hook: PathBuf,

    pub operator_binary: PathBuf,
    pub windows_sshd_config_file: PathBuf,
}

impl RipuhPaths {
    pub fn production() -> Self {
        match HostPlatform::current() {
            HostPlatform::Linux => Self::linux_production(),
            HostPlatform::Windows => Self::windows_production(),
        }
    }

    pub fn linux_production() -> Self {
        Self::from_roots(
            HostPlatform::Linux,
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/var/log/ripuh"),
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
            PathBuf::from("/etc/ssh/sshd_config"),
        )
    }

    pub fn windows_production() -> Self {
        let program_root = PathBuf::from(r"C:\Program Files\Ripuh");
        let host_root = PathBuf::from(r"C:\ProgramData\Ripuh");
        let config_root = host_root.join("config");
        let state_root = host_root.join("state");
        let ingress_root = host_root.join("ingress");

        Self::from_roots(
            HostPlatform::Windows,
            program_root.clone(),
            host_root.join("logs"),
            config_root.clone(),
            host_root.join("apps"),
            state_root,
            ingress_root,
            host_root.join("platform/systemd-unused"),
            program_root.join("ripuh-priv.exe"),
            program_root.join("ripuh.exe"),
            host_root.join("platform/sudoers-unused"),
            host_root.join("platform/sshd-dropin-unused"),
            host_root.join("platform/nginx-unused.conf"),
            host_root.join("platform/certbot-unused"),
            host_root.join("platform/certbot-hook-unused"),
            PathBuf::from(r"C:\ProgramData\ssh\sshd_config"),
        )
    }

    /// Existing tests remain Linux-oriented. Windows tests opt in explicitly through
    /// `isolated_for` so host-platform assumptions are visible at the call site.
    pub fn isolated(root: impl AsRef<Path>) -> Self {
        Self::isolated_for(root, HostPlatform::Linux)
    }

    pub fn isolated_for(root: impl AsRef<Path>, platform: HostPlatform) -> Self {
        let root = root.as_ref();
        match platform {
            HostPlatform::Linux => Self::from_roots(
                HostPlatform::Linux,
                root.join("usr/local/bin"),
                root.join("var/log/ripuh"),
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
                root.join("etc/ssh/sshd_config"),
            ),
            HostPlatform::Windows => {
                let host_root = root.join("ProgramData/Ripuh");
                let program_root = root.join("Program Files/Ripuh");
                Self::from_roots(
                    HostPlatform::Windows,
                    program_root.clone(),
                    host_root.join("logs"),
                    host_root.join("config"),
                    host_root.join("apps"),
                    host_root.join("state"),
                    host_root.join("ingress"),
                    host_root.join("platform/systemd-unused"),
                    program_root.join("ripuh-priv.exe"),
                    program_root.join("ripuh.exe"),
                    host_root.join("platform/sudoers-unused"),
                    host_root.join("platform/sshd-dropin-unused"),
                    host_root.join("platform/nginx-unused.conf"),
                    host_root.join("platform/certbot-unused"),
                    host_root.join("platform/certbot-hook-unused"),
                    root.join("ProgramData/ssh/sshd_config"),
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn from_roots(
        platform: HostPlatform,
        program_root: PathBuf,
        logs_root: PathBuf,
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
        windows_sshd_config_file: PathBuf,
    ) -> Self {
        let incoming_dir = ingress_root.join("incoming");
        Self {
            platform,
            program_root,
            logs_root,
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
            windows_sshd_config_file,
        }
    }

    pub fn launcher_binary(&self) -> PathBuf {
        match self.platform {
            HostPlatform::Linux => self.privileged_binary.with_file_name("ripuh-host"),
            HostPlatform::Windows => self.program_root.join("ripuh-host.exe"),
        }
    }

    pub fn linux_homes_root(&self) -> PathBuf {
        self.state_root.join("homes")
    }

    pub fn module_marker(&self, name: &str) -> PathBuf {
        self.modules_dir.join(format!("{name}.toml"))
    }
}
