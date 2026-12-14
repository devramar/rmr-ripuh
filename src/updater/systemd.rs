//! systemd units that turn completed ingress uploads into one-shot updater work.

use crate::config::RipuhPaths;

pub const UPDATER_USER: &str = "updater";
pub const UPDATER_PATH_UNIT: &str = "ripuh-updater.path";
pub const UPDATER_SERVICE_UNIT: &str = "ripuh-updater.service";

pub fn render_path_unit(paths: &RipuhPaths) -> String {
    format!(
        "[Unit]\n\
         Description=Watch for completed RIPUH artifact uploads\n\n\
         [Path]\n\
         DirectoryNotEmpty={}\n\
         Unit={}\n\n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        paths.incoming_ready_dir.display(),
        UPDATER_SERVICE_UNIT,
    )
}

pub fn render_service_unit(paths: &RipuhPaths) -> String {
    // The updater needs sudo access to a very small set of ripuh-priv operations, so
    // NoNewPrivileges cannot be enabled here. Filesystem and kernel-facing access is
    // still narrowed around the three trees the updater legitimately mutates.
    format!(
        "[Unit]\n\
         Description=Process completed RIPUH artifact uploads\n\
         After=network.target\n\n\
         [Service]\n\
         Type=oneshot\n\
         User={UPDATER_USER}\n\
         Group={UPDATER_USER}\n\
         ExecStart={} updater process\n\
         PrivateTmp=true\n\
         PrivateDevices=true\n\
         ProtectSystem=strict\n\
         ProtectHome=true\n\
         ProtectKernelTunables=true\n\
         ProtectKernelModules=true\n\
         ProtectKernelLogs=true\n\
         ProtectControlGroups=true\n\
         ProtectClock=true\n\
         LockPersonality=true\n\
         RestrictRealtime=true\n\
         UMask=0077\n\
         ReadWritePaths={} {} {}\n\n",
        paths.operator_binary.display(),
        paths.ingress_root.display(),
        paths.state_root.display(),
        paths.apps_root.display(),
    )
}
