//! Read-only host diagnostics for RIPUH-managed state.
//!
//! `doctor` deliberately reports drift rather than repairing it. Repair belongs to
//! `ripuh install`, where privileged mutations remain explicit and transactional.

use crate::app::{AppRegistry, SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::deploy_keys::DeployKeyRegistry;
use crate::edge::{
    CERTBOT_SERVICE, CERTBOT_TIMER, EdgeRouteRegistry, certbot_service, certbot_timer,
    module_is_installed, nginx, renewal_hook, EdgeProviderKind, load_provider_selection,
};
use crate::error::Result;
use crate::hooks::HookRegistry;
use crate::platform::HostPlatform;
use crate::updater::{ssh, systemd};
use crate::util::command::{CommandRunner, CommandSpec};
use crate::util::executable::find_on_path;
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckLevel {
    Ok,
    Warn,
    Error,
}

#[derive(Clone, Debug)]
pub struct DoctorCheck {
    pub level: CheckLevel,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn healthy(&self) -> bool {
        !self
            .checks
            .iter()
            .any(|check| check.level == CheckLevel::Error)
    }
}

pub fn run_doctor<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<DoctorReport> {
    if paths.platform == HostPlatform::Windows {
        return run_windows_doctor(runner, paths);
    }

    let mut checks = Vec::new();

    check_platform(&mut checks);
    check_required_commands(&mut checks);
    check_directories(&mut checks, paths);
    check_linux_directory_permissions(&mut checks, paths);
    check_system_accounts(&mut checks, runner);
    check_control_plane(&mut checks, runner, paths);
    check_deploy_keys(&mut checks, paths);
    check_applications(&mut checks, runner, paths);
    check_hooks(&mut checks, paths);
    check_edge_modules(&mut checks, runner, paths);
    check_operational_residue(&mut checks, paths);

    Ok(DoctorReport { checks })
}

fn run_windows_doctor<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<DoctorReport> {
    let mut checks = Vec::new();

    check_windows_platform(&mut checks, runner);
    check_windows_commands(&mut checks, runner);
    check_directories(&mut checks, paths);
    check_windows_control_plane(&mut checks, runner, paths);
    check_windows_registries(&mut checks, paths, runner);
    check_operational_residue(&mut checks, paths);

    Ok(DoctorReport { checks })
}

fn check_windows_platform<R: CommandRunner>(checks: &mut Vec<DoctorCheck>, runner: &R) {
    let spec = CommandSpec::new("powershell.exe").args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "[Environment]::OSVersion.Version.Build",
    ]);
    match runner.run(&spec) {
        Ok(output) if output.is_success() => match output.stdout_string().parse::<u32>() {
            Ok(build) if build >= 19044 => checks.push(ok(format!(
                "Windows host build {build} meets the initial compatibility floor"
            ))),
            Ok(build) => checks.push(error(format!(
                "Windows build {build} is below the required 19044 compatibility floor"
            ))),
            Err(_) => checks.push(error("Windows build number could not be parsed")),
        },
        Ok(_) => checks.push(error("unable to query Windows build number")),
        Err(err) => checks.push(error(format!(
            "unable to query Windows build number: {err}"
        ))),
    }
}

fn check_windows_commands<R: CommandRunner>(checks: &mut Vec<DoctorCheck>, runner: &R) {
    for command in [
        "powershell.exe",
        "sc.exe",
        "icacls.exe",
        "ssh.exe",
        "sshd.exe",
    ] {
        let spec = CommandSpec::new("where.exe").arg(command);
        if runner
            .run(&spec)
            .map(|output| output.is_success())
            .unwrap_or(false)
        {
            checks.push(ok(format!(
                "required Windows command '{command}' is available"
            )));
        } else {
            checks.push(error(format!(
                "required Windows command '{command}' was not found on PATH"
            )));
        }
    }
}

fn check_windows_control_plane<R: CommandRunner>(
    checks: &mut Vec<DoctorCheck>,
    runner: &R,
    paths: &RipuhPaths,
) {
    if paths.operator_binary.is_file() {
        checks.push(ok(format!(
            "operator binary exists: {}",
            paths.operator_binary.display()
        )));
    } else {
        checks.push(warn(format!(
            "operator binary is missing: {}",
            paths.operator_binary.display()
        )));
    }

    let sshd = CommandSpec::new("sc.exe").args(["query", "sshd"]);
    match runner.run(&sshd) {
        Ok(output) if output.is_success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            if text.contains("RUNNING") {
                checks.push(ok(
                    "Windows OpenSSH Server service is installed and running",
                ));
            } else if text.contains("STATE") {
                checks.push(warn(
                    "Windows OpenSSH Server service is installed but is not running",
                ));
            } else {
                checks.push(warn(
                    "Windows OpenSSH Server service exists but state is unclear",
                ));
            }
        }
        Ok(_) => checks.push(error("Windows OpenSSH Server service is not installed")),
        Err(err) => checks.push(error(format!(
            "failed querying Windows OpenSSH Server service: {err}"
        ))),
    }

    if paths.program_root.join("ripuh-host.exe").is_file() {
        checks.push(ok("Windows application service host is installed"));
    } else {
        checks.push(error(
            "Windows application service host ripuh-host.exe is missing",
        ));
    }
    #[cfg(windows)]
    if *paths == RipuhPaths::production() {
        match crate::platform::windows::broker::running_pid(paths) {
            Ok(pid) => checks.push(ok(format!(
                "Windows Ripuh.Host broker is running (PID {pid})"
            ))),
            Err(err) => checks.push(error(format!("Windows Ripuh.Host broker: {err}"))),
        }
    }
    #[cfg(not(windows))]
    checks.push(warn(
        "Windows Ripuh.Host SCM status requires a native Windows host",
    ));
}

fn check_windows_registries<R: CommandRunner>(
    checks: &mut Vec<DoctorCheck>,
    paths: &RipuhPaths,
    runner: &R,
) {
    #[cfg(not(windows))]
    let _ = runner;
    match AppRegistry::new(paths.clone()).list() {
        Ok(apps) if apps.is_empty() => {
            checks.push(ok("application registry is readable and empty"))
        }
        Ok(apps) => {
            #[cfg(windows)]
            {
                use crate::platform::{ServiceManager, windows::scm::WindowsServiceManager};
                let manager = WindowsServiceManager::new(paths);
                for app in &apps {
                    match crate::platform::windows::administration::verify_release_layout(
                        runner, app,
                    ) {
                        Ok(()) => checks.push(ok(format!(
                            "{} release layout and root ACLs validate",
                            app.name
                        ))),
                        Err(err) => {
                            checks.push(error(format!("{} release layout: {err}", app.name)))
                        }
                    }
                    match manager.status(app) {
                        Ok(status) if status.active_state != "not-found" => checks.push(ok(
                            format!("{} SCM service: {}", app.name, status.display_state()),
                        )),
                        Ok(_) => checks.push(error(format!("{} SCM service missing", app.name))),
                        Err(err) => checks.push(error(format!("{} SCM service: {err}", app.name))),
                    }
                }
            }
            #[cfg(not(windows))]
            checks.push(warn(format!(
                "{} Windows application config(s) validate; native SCM inspection requires Windows",
                apps.len()
            )));
        }
        Err(err) => checks.push(error(format!(
            "application registry validation failed: {err}"
        ))),
    }

    match HookRegistry::new(paths.clone()).list() {
        Ok(hooks) if hooks.is_empty() => {
            checks.push(ok("trusted hook registry is readable and empty"))
        }
        Ok(hooks) => checks.push(warn(format!(
            "{} trusted hook(s) validate, but Windows hook execution arrives in W7",
            hooks.len()
        ))),
        Err(err) => checks.push(error(format!("hook registry validation failed: {err}"))),
    }

    match DeployKeyRegistry::new(paths.clone()).list() {
        Ok(keys) if keys.is_empty() => checks.push(warn(
            "no Windows deployment identities are authorised yet (planned W6)",
        )),
        Ok(keys) => checks.push(warn(format!(
            "{} deployment key(s) exist; Windows OpenSSH rendering arrives in W6",
            keys.len()
        ))),
        Err(err) => checks.push(error(format!(
            "deployment key registry validation failed: {err}"
        ))),
    }
}

fn check_platform(checks: &mut Vec<DoctorCheck>) {
    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let id = os_release
        .lines()
        .find_map(|line| line.strip_prefix("ID="))
        .map(|value| value.trim_matches('"'))
        .unwrap_or("unknown");

    if id == "ubuntu" {
        checks.push(ok("Ubuntu host detected"));
    } else {
        checks.push(warn(format!("host OS is '{id}'; RIPUH 1.0 targets Ubuntu")));
    }
}

fn check_required_commands(checks: &mut Vec<DoctorCheck>) {
    for command in [
        "systemctl",
        "journalctl",
        "id",
        "sudo",
        "sshd",
        "runuser",
        "timeout",
        "apt-get",
        "visudo",
        "useradd",
        "getent",
        "install",
    ] {
        if find_on_path(command).is_some() {
            checks.push(ok(format!("required command '{command}' is available")));
        } else {
            checks.push(error(format!(
                "required command '{command}' was not found on PATH"
            )));
        }
    }
}

fn check_directories(checks: &mut Vec<DoctorCheck>, paths: &RipuhPaths) {
    for (path, label) in [
        (&paths.config_root, "configuration root"),
        (&paths.apps_dir, "application registry"),
        (&paths.hooks_dir, "hook registry"),
        (&paths.deploy_keys_dir, "deployment key registry"),
        (&paths.state_root, "state root"),
        (&paths.incoming_payloads_dir, "incoming payloads"),
        (&paths.incoming_ready_dir, "incoming ready markers"),
        (&paths.quarantine_dir, "quarantine"),
    ] {
        if path.is_dir() {
            checks.push(ok(format!("{label} exists: {}", path.display())));
        } else {
            checks.push(warn(format!("{label} does not exist: {}", path.display())));
        }
    }
}

fn check_linux_directory_permissions(checks: &mut Vec<DoctorCheck>, paths: &RipuhPaths) {
    let homes = paths.linux_homes_root();
    checks.push(check_root_owned_not_writable(
        &homes,
        "application homes root",
    ));
    for (path, label) in [
        (&paths.config_root, "configuration root"),
        (&paths.apps_dir, "application registry"),
        (&paths.hooks_dir, "hook registry"),
        (&paths.deploy_keys_dir, "deployment key registry"),
    ] {
        if path.exists() {
            checks.push(check_root_owned_not_writable(path, label));
        }
    }
}

fn check_system_accounts<R: CommandRunner>(checks: &mut Vec<DoctorCheck>, runner: &R) {
    for user in [ssh::DEPLOY_USER, systemd::UPDATER_USER] {
        let spec = CommandSpec::new("id").args(["-u", user]);
        if runner
            .run(&spec)
            .map(|output| output.is_success())
            .unwrap_or(false)
        {
            checks.push(ok(format!("system account '{user}' exists")));
        } else {
            checks.push(warn(format!("system account '{user}' is missing")));
        }
    }
}

fn check_control_plane<R: CommandRunner>(
    checks: &mut Vec<DoctorCheck>,
    runner: &R,
    paths: &RipuhPaths,
) {
    let launcher = paths.launcher_binary();
    if launcher.is_file() {
        checks.push(check_root_owned_not_writable(
            &launcher,
            "application launcher",
        ));
    } else {
        checks.push(error(format!(
            "application launcher is missing: {}",
            launcher.display()
        )));
    }
    if paths.privileged_binary.is_file() {
        checks.push(check_root_owned_not_writable(
            &paths.privileged_binary,
            "privileged helper",
        ));
    } else {
        checks.push(warn(format!(
            "privileged helper is missing: {}",
            paths.privileged_binary.display()
        )));
    }

    if paths.operator_binary.is_file() {
        checks.push(check_root_owned_not_writable(
            &paths.operator_binary,
            "operator binary",
        ));
    } else {
        checks.push(warn(format!(
            "operator binary is missing: {}",
            paths.operator_binary.display()
        )));
    }

    let path_unit = paths.systemd_unit_dir.join(systemd::UPDATER_PATH_UNIT);
    let service_unit = paths.systemd_unit_dir.join(systemd::UPDATER_SERVICE_UNIT);
    check_exact_file(
        checks,
        &path_unit,
        &systemd::render_path_unit(paths),
        "updater path unit",
    );
    check_exact_file(
        checks,
        &service_unit,
        &systemd::render_service_unit(paths),
        "updater service unit",
    );

    let active = CommandSpec::new("systemctl").args(["is-active", systemd::UPDATER_PATH_UNIT]);
    if runner
        .run(&active)
        .map(|output| output.is_success())
        .unwrap_or(false)
    {
        checks.push(ok("updater path unit is active"));
    } else {
        checks.push(warn("updater path unit is not active"));
    }

    let authorized_keys = DeployKeyRegistry::new(paths.clone()).authorized_keys_path();
    check_exact_file(
        checks,
        &paths.sshd_dropin_file,
        &ssh::render_sshd_dropin(paths, &authorized_keys),
        "deploy SSH restriction drop-in",
    );

    if paths.sudoers_file.is_file() {
        checks.push(check_root_owned_not_writable(
            &paths.sudoers_file,
            "RIPUH sudoers policy",
        ));
    } else {
        checks.push(warn(format!(
            "RIPUH sudoers policy is missing: {}",
            paths.sudoers_file.display()
        )));
    }
}

fn check_deploy_keys(checks: &mut Vec<DoctorCheck>, paths: &RipuhPaths) {
    let rendered_path = paths.ssh_dir.join("deploy_authorized_keys");
    let registry = DeployKeyRegistry::new(paths.clone());

    match registry.list() {
        Ok(keys) if keys.is_empty() => {
            checks.push(warn(
                "deploy account has no authorised deployment identities",
            ));
        }
        Ok(keys) => {
            checks.push(ok(format!(
                "{} deployment identity key(s) registered",
                keys.len()
            )));
            match (
                fs::read_to_string(&rendered_path),
                registry.rendered_authorized_keys(),
            ) {
                (Ok(actual), Ok(expected)) if actual == expected => {
                    checks.push(ok("deploy authorized keys match the named registry"));
                }
                (Ok(_), Ok(_)) => {
                    checks.push(error(
                        "deploy authorized keys differ from the named registry",
                    ));
                }
                (Err(err), _) if err.kind() == std::io::ErrorKind::NotFound => {
                    checks.push(error(
                        "deployment key registry exists but rendered authorized_keys is missing",
                    ));
                }
                (Err(err), _) => checks.push(error(format!(
                    "failed reading deploy authorized keys: {err}"
                ))),
                (_, Err(err)) => checks.push(error(format!(
                    "failed rendering deployment key registry: {err}"
                ))),
            }
        }
        Err(err) => checks.push(error(format!(
            "deployment key registry validation failed: {err}"
        ))),
    }
}

fn check_applications<R: CommandRunner>(
    checks: &mut Vec<DoctorCheck>,
    runner: &R,
    paths: &RipuhPaths,
) {
    let registry = AppRegistry::new(paths.clone());
    match registry.list() {
        Ok(apps) => {
            checks.push(ok(format!(
                "{} registered application(s) validated",
                apps.len()
            )));
            let units = SystemdUnitStore::new(runner, paths.systemd_unit_dir.clone());
            for app in apps {
                #[cfg(unix)]
                checks.push(check_linux_app_home(runner, paths, &app));
                match crate::deployment::ReleaseStore::current_release(&app) {
                    Ok(Some(id)) => checks.push(ok(format!("{} active release: {id}", app.name))),
                    Ok(None) => checks.push(warn(format!("{} has no active release", app.name))),
                    Err(err) => {
                        checks.push(error(format!("{} activation marker: {err}", app.name)))
                    }
                }
                match units.matches(&app) {
                    Ok(true) => checks.push(ok(format!(
                        "{} systemd unit matches generated config",
                        app.name
                    ))),
                    Ok(false) => checks.push(warn(format!(
                        "{} systemd unit is missing or differs from generated config",
                        app.name
                    ))),
                    Err(err) => checks.push(error(format!(
                        "{} systemd unit check failed: {err}",
                        app.name
                    ))),
                }
            }
        }
        Err(err) => checks.push(error(format!(
            "application registry validation failed: {err}"
        ))),
    }
}

#[cfg(unix)]
fn check_linux_app_home<R: CommandRunner>(
    runner: &R,
    paths: &RipuhPaths,
    app: &crate::app::AppConfig,
) -> DoctorCheck {
    use std::os::unix::fs::MetadataExt;
    let home = paths.linux_homes_root().join(app.name.as_str());
    let spec = CommandSpec::new("getent").args(["passwd", app.service_user.as_str()]);
    let result = (|| -> Result<()> {
        let text = runner.run(&spec)?.ensure_success(&spec)?.stdout_string();
        let fields: Vec<_> = text.split(':').collect();
        let metadata = fs::symlink_metadata(&home)?;
        if fields.len() != 7
            || fields[0] != app.service_user.as_str()
            || Path::new(fields[5]) != home
            || fields[6] != "/usr/sbin/nologin"
            || fields[2].parse::<u32>().ok() != Some(metadata.uid())
            || fields[3].parse::<u32>().ok() != Some(metadata.gid())
            || metadata.uid() == 0
            || !metadata.is_dir()
            || metadata.mode() & 0o777 != 0o700
        {
            return Err(crate::RipuhError::Validation(
                "account home, ownership, mode or shell differs from RIPUH policy".into(),
            ));
        }
        Ok(())
    })();
    match result {
        Ok(()) => ok(format!("{} private account home validates", app.name)),
        Err(err) => error(format!("{} account home: {err}", app.name)),
    }
}

fn check_hooks(checks: &mut Vec<DoctorCheck>, paths: &RipuhPaths) {
    match HookRegistry::new(paths.clone()).list() {
        Ok(hooks) => checks.push(ok(format!("{} trusted hook(s) validated", hooks.len()))),
        Err(err) => checks.push(error(format!("hook registry validation failed: {err}"))),
    }
}

fn check_edge_modules<R: CommandRunner>(
    checks: &mut Vec<DoctorCheck>,
    runner: &R,
    paths: &RipuhPaths,
) {
    let selected = match load_provider_selection(paths).and_then(|kind| {
        kind.require_supported(paths.platform)?;
        Ok(kind)
    }) {
        Ok(kind) => kind,
        Err(err) => {
            checks.push(error(format!("edge provider selection: {err}")));
            return;
        }
    };
    checks.push(ok(format!("edge provider: {selected}")));
    match EdgeRouteRegistry::new(paths.clone()).list().and_then(|routes| crate::edge::validate_retained_routes(paths, &routes)) {
        Ok(()) => checks.push(ok("saved edge routes reference registered applications")),
        Err(err) => checks.push(error(format!("saved edge routes: {err}"))),
    }
    if selected == EdgeProviderKind::None {
        match EdgeRouteRegistry::new(paths.clone()).list() {
            Ok(routes) if !routes.is_empty() => match crate::edge::routes_detached(paths) {
                Ok(true) => checks.push(ok(format!("{} saved edge route(s) intentionally unplugged", routes.len()))),
                Ok(false) => checks.push(error("edge routes exist without a selected provider")),
                Err(err) => checks.push(error(format!("edge detach state: {err}"))),
            },
            Err(err) => checks.push(error(format!("edge route registry validation failed: {err}"))),
            _ => {}
        }
        return;
    }
    if selected == EdgeProviderKind::Cloudflare {
        match crate::edge::EdgeManager::new(runner, paths.clone()).status() {
            Ok(status) if !status.provider_installed => checks.push(error("Cloudflare is selected but installation is incomplete")),
            Ok(status) if !status.provider_active => checks.push(warn("Cloudflare connector is installed but inactive")),
            Ok(_) => checks.push(ok("Cloudflare connector service is active (public connectivity not tested)")),
            Err(err) => checks.push(error(format!("Cloudflare connector status: {err}"))),
        }
        if module_is_installed(paths, "cloudflare") {
            match crate::edge::diagnose_cloudflare(paths) {
                Ok(true) => checks.push(ok("Cloudflare unit, ingress and private credential match saved configuration")),
                Ok(false) => checks.push(ok("Cloudflare unit, ingress and credential permissions validated (secret contents require root)")),
                Err(err) => checks.push(error(format!("Cloudflare managed configuration: {err}"))),
            }
            let version = CommandSpec::new("/usr/bin/cloudflared").arg("--version");
            if runner.run(&version).is_ok_and(|output| output.is_success()) {
                checks.push(ok("Cloudflare connector executable is available"));
            } else {
                checks.push(error("Cloudflare connector executable is unavailable"));
            }
        }
        return;
    }
    if !module_is_installed(paths, "nginx") {
        checks.push(error("Nginx is selected but the module is not installed"));
        return;
    }
    if module_is_installed(paths, "nginx") {
        if find_on_path("nginx").is_some() {
            checks.push(ok("optional Nginx module command is available"));
        } else {
            checks.push(error(
                "Nginx module is registered but nginx was not found on PATH",
            ));
        }

        match EdgeRouteRegistry::new(paths.clone()).list() {
            Ok(routes) => {
                checks.push(ok(format!(
                    "{} Nginx edge route(s) validated",
                    routes.len()
                )));
                check_exact_file(
                    checks,
                    &paths.nginx_config_file,
                    &nginx::render(paths, &routes),
                    "RIPUH Nginx configuration",
                );
            }
            Err(err) => checks.push(error(format!(
                "edge route registry validation failed: {err}"
            ))),
        }

        let active = CommandSpec::new("systemctl").args(["is-active", "nginx"]);
        if runner
            .run(&active)
            .map(|output| output.is_success())
            .unwrap_or(false)
        {
            checks.push(ok("Nginx service is active"));
        } else {
            checks.push(warn(
                "Nginx module is installed but nginx service is not active",
            ));
        }
    }

    if module_is_installed(paths, "auto-tls") {
        if find_on_path("certbot").is_some() {
            checks.push(ok("automatic TLS Certbot command is available"));
        } else {
            checks.push(error(
                "auto-tls module is registered but certbot was not found on PATH",
            ));
        }

        check_exact_file(
            checks,
            &paths.certbot_deploy_hook,
            &renewal_hook(),
            "Certbot deploy hook",
        );
        check_exact_file(
            checks,
            &paths.systemd_unit_dir.join(CERTBOT_SERVICE),
            &certbot_service(),
            "Certbot renewal service",
        );
        check_exact_file(
            checks,
            &paths.systemd_unit_dir.join(CERTBOT_TIMER),
            &certbot_timer(),
            "Certbot renewal timer",
        );

        let active = CommandSpec::new("systemctl").args(["is-active", CERTBOT_TIMER]);
        if runner
            .run(&active)
            .map(|output| output.is_success())
            .unwrap_or(false)
        {
            checks.push(ok("Certbot renewal timer is active"));
        } else {
            checks.push(warn(
                "auto-tls module is installed but renewal timer is not active",
            ));
        }
    }
}

fn check_operational_residue(checks: &mut Vec<DoctorCheck>, paths: &RipuhPaths) {
    let staging_count = count_entries(&paths.staging_dir);
    if staging_count > 0 {
        checks.push(warn(format!(
            "{staging_count} staging item(s) remain from current/interrupted deployments"
        )));
    }

    let quarantine_count = count_entries(&paths.quarantine_dir);
    if quarantine_count > 0 {
        checks.push(warn(format!(
            "{quarantine_count} quarantined upload(s) require review"
        )));
    }

    if paths.platform == HostPlatform::Linux && Path::new("/var/run/reboot-required").exists() {
        checks.push(warn("Ubuntu reports that a reboot is required"));
    }
}

fn check_exact_file(checks: &mut Vec<DoctorCheck>, path: &Path, expected: &str, label: &str) {
    match fs::read_to_string(path) {
        Ok(actual) if actual == expected => {
            checks.push(ok(format!("{label} matches RIPUH configuration")));
        }
        Ok(_) => checks.push(warn(format!(
            "{label} differs from RIPUH configuration: {}",
            path.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            checks.push(warn(format!("{label} is missing: {}", path.display())))
        }
        Err(err) => checks.push(error(format!("failed reading {label}: {err}"))),
    }
}

fn count_entries(path: &Path) -> usize {
    fs::read_dir(path)
        .map(|entries| entries.filter_map(|entry| entry.ok()).count())
        .unwrap_or(0)
}

#[cfg(unix)]
fn check_root_owned_not_writable(path: &Path, label: &str) -> DoctorCheck {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    match fs::metadata(path) {
        Ok(metadata) if metadata.uid() == 0 && metadata.permissions().mode() & 0o022 == 0 => ok(
            format!("{label} is root-owned and not group/world-writable"),
        ),
        Ok(metadata) => error(format!(
            "{label} ownership/mode is unsafe (uid={}, mode={:o})",
            metadata.uid(),
            metadata.permissions().mode() & 0o7777
        )),
        Err(err) => error(format!("failed checking {label}: {err}")),
    }
}

#[cfg(not(unix))]
fn check_root_owned_not_writable(_path: &Path, label: &str) -> DoctorCheck {
    warn(format!(
        "{label} ownership check is unavailable on this platform"
    ))
}

fn ok(message: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        level: CheckLevel::Ok,
        message: message.into(),
    }
}

fn warn(message: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        level: CheckLevel::Warn,
        message: message.into(),
    }
}

fn error(message: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        level: CheckLevel::Error,
        message: message.into(),
    }
}
