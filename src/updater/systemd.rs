use crate::config::RipuhPaths;

pub const UPDATER_PATH_UNIT: &str = "ripuh-updater.path";
pub const UPDATER_SERVICE_UNIT: &str = "ripuh-updater.service";

pub fn render_path_unit(paths:&RipuhPaths)->String{
    format!("[Unit]\nDescription=Watch for completed RIPUH artifact uploads\n\n[Path]\nDirectoryNotEmpty={}\nUnit={}\n\n[Install]\nWantedBy=multi-user.target\n",paths.incoming_ready_dir.display(),UPDATER_SERVICE_UNIT)
}

pub fn render_service_unit(paths:&RipuhPaths)->String{
    format!("[Unit]\nDescription=Process completed RIPUH artifact uploads\nAfter=network.target\n\n[Service]\nType=oneshot\nUser=updater\nGroup=updater\nExecStart={} updater process\nNoNewPrivileges=true\nPrivateTmp=true\nProtectSystem=strict\nProtectHome=true\nReadWritePaths={} {} {}\n\n",paths.operator_binary.display(),paths.ingress_root.display(),paths.state_root.display(),paths.apps_root.display())
}
