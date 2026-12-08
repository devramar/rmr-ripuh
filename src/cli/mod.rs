//! Human-facing VM/operator CLI.
//!
//! This layer parses intent and delegates to validated domain services. It should stay
//! deliberately boring: application, deployment, hook, updater, and edge algorithms live
//! in their owning modules rather than accumulating inside command dispatch.

use crate::app::{AppManager, AppName, AppRegistry, RawAppConfig, ValidationPolicy};
use crate::config::RipuhPaths;
use crate::deploy_keys::{DeployIdentityName, DeployKeyRegistry};
use crate::deployment::{
    AppStateStore, ArtifactName, ReleaseId, ReleaseStore,
    read_checksum_file,
};
use crate::doctor::{CheckLevel, run_doctor};
use crate::edge::{EdgeHost, EdgeManager, EdgeRouteRegistry, RawEdgeRoute, TlsMode};
use crate::error::{Result, RipuhError};
use crate::hooks::{HookId, HookRegistry};
use crate::install::{InstallOptions, Installer};
use crate::platform::LogOptions;
use crate::privilege::{PrivilegedClient, PrivilegedServiceManager};
use crate::uninstall::{UninstallOptions, Uninstaller};
use crate::util::command::{CommandRunner, ProcessCommandRunner};
use clap::{Args, Parser, Subcommand};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(name = "ripuh", about = "Ramar IP Update Handler", version = crate::VERSION)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Print the RIPUH version.
    Version,
    /// Bootstrap or repair a supported host.
    Install(InstallArgs),
    /// Remove the RIPUH control plane, optionally purging managed state.
    Uninstall(UninstallArgs),
    /// Inspect the host and RIPUH configuration without changing it.
    Doctor,
    /// List registered applications and native service state.
    List,
    /// Register an application and install its native service.
    Add(AddArgs),
    /// Remove an application registration and generated service.
    Remove(RemoveArgs),
    /// Print a default application definition without provisioning.
    Template { app: String },
    /// Validate a proposed registration or edit without provisioning.
    Preflight(ConfigFileArgs),
    /// Replace a registered application configuration.
    Configure(ConfigFileArgs),
    /// Manage trusted host-side lifecycle hooks.
    Hooks(HooksArgs),
    /// Manage named public keys authorised for restricted artifact uploads.
    DeployKeys(DeployKeysArgs),
    /// Inspect or run the automatic artifact updater.
    Updater(UpdaterArgs),
    /// Manage first-class Nginx edge routes and automatic TLS.
    Edge(EdgeArgs),
    /// Application command in the form: ripuh <app> <command>.
    #[command(external_subcommand)]
    App(Vec<OsString>),
}

#[derive(Args, Debug)]
struct InstallArgs {
    /// Optional module-only install: edge or auto-tls.
    module: Option<String>,
    #[arg(long)]
    deploy_authorized_key: Option<PathBuf>,
    #[arg(long)]
    deploy_identity: Option<String>,
    #[arg(long)]
    skip_system_upgrade: bool,
    #[arg(long)]
    non_interactive: bool,
    /// Install the optional edge module during base bootstrap.
    #[arg(long = "edge", alias = "nginx")]
    nginx: bool,
    /// Install automatic TLS during base bootstrap (implies edge).
    #[arg(long)]
    auto_tls: bool,
    /// ACME account email for auto-tls.
    #[arg(long, alias = "tls-email")]
    email: Option<String>,
}

#[derive(Args, Debug)]
struct UninstallArgs {
    /// Also stop/remove managed app units and delete RIPUH config, releases and state.
    #[arg(long)]
    purge: bool,
}

#[derive(Args, Debug)]
struct AddArgs {
    app: String,
    /// Load the application definition from TOML. The name must match <app>.
    #[arg(long)]
    from: Option<PathBuf>,
    /// Initial private environment file; refuses to overwrite an existing file.
    #[arg(long)]
    environment_from: Option<PathBuf>,
    /// Relative executable path beneath the active release.
    #[arg(long)]
    entrypoint: Option<PathBuf>,
    #[arg(long)]
    description: Option<String>,
    #[arg(long)]
    install_root: Option<PathBuf>,
    #[arg(long)]
    environment_file: Option<PathBuf>,
    #[arg(long)]
    keep_releases: Option<u32>,
}

#[derive(Args, Debug)]
struct ConfigFileArgs {
    app: String,
    #[arg(long)]
    from: PathBuf,
    #[arg(long)]
    environment_from: Option<PathBuf>,
    /// Validate against an existing application instead of a new registration.
    #[arg(long)]
    edit: bool,
}

#[derive(Args, Debug)]
struct RemoveArgs {
    app: String,
}

#[derive(Args, Debug)]
struct UpdaterArgs {
    #[command(subcommand)]
    command: UpdaterCommand,
}

#[derive(Subcommand, Debug)]
enum UpdaterCommand {
    Status,
    Process,
}

#[derive(Args, Debug)]
struct EdgeArgs {
    #[command(subcommand)]
    command: EdgeCommand,
}

#[derive(Subcommand, Debug)]
enum EdgeCommand {
    Status,
    Routes,
    Route {
        #[command(subcommand)]
        command: EdgeRouteCommand,
    },
    Test,
    Reload,
    Tls {
        #[command(subcommand)]
        command: EdgeTlsCommand,
    },
}

#[derive(Subcommand, Debug)]
enum EdgeRouteCommand {
    Add(EdgeRouteArgs),
    Edit(EdgeRouteArgs),
    Show { host: String },
    Remove { host: String },
}

#[derive(Args, Debug)]
struct EdgeRouteArgs {
    host: String,
    #[arg(long)]
    app: String,
    #[arg(long)]
    upstream: String,
    #[arg(long, default_value = "none")]
    tls: String,
}

#[derive(Subcommand, Debug)]
enum EdgeTlsCommand {
    Issue {
        host: String,
    },
    Renew {
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args, Debug)]
struct DeployKeysArgs {
    #[command(subcommand)]
    command: DeployKeysCommand,
}

#[derive(Subcommand, Debug)]
enum DeployKeysCommand {
    List,
    Add {
        identity: String,
        public_key: PathBuf,
    },
    Remove {
        identity: String,
    },
}

#[derive(Args, Debug)]
struct HooksArgs {
    #[command(subcommand)]
    command: HooksCommand,
}

#[derive(Subcommand, Debug)]
enum HooksCommand {
    List,
    Show {
        id: String,
    },
    Add {
        script: PathBuf,
        #[arg(long)]
        event: String,
        #[arg(long)]
        app: Option<String>,
        #[arg(long, default_value_t = 0)]
        order: i32,
        #[arg(long, default_value_t = 30)]
        timeout: u32,
    },
    Remove {
        id: String,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    Test {
        id: String,
    },
}

#[derive(Parser, Debug)]
struct AppInvocation {
    app: String,
    #[command(subcommand)]
    command: AppCommand,
}

#[derive(Subcommand, Debug)]
enum AppCommand {
    Config,
    Validate,
    Status,
    Start,
    Stop,
    Restart,
    Logs(LogArgs),
    /// Enable startup at boot without starting the service.
    Enable,
    /// Disable startup at boot without stopping the service.
    Disable,
    /// Deploy a validated .tar.gz artifact and activate its immutable release.
    Deploy(DeployArgs),
    /// List installed immutable releases.
    Releases,
    /// Activate a previous or explicitly named release.
    Rollback(RollbackArgs),
    /// Inspect or select an installed immutable release.
    Version {
        #[command(subcommand)]
        command: VersionCommand,
    },
    /// Apply release-retention policy immediately.
    Prune,
}

#[derive(Subcommand, Debug)]
enum VersionCommand {
    List,
    Current,
    Set {
        release: String,
        #[arg(long)]
        restart_now: bool,
    },
}

#[derive(Args, Debug)]
struct DeployArgs {
    artifact: PathBuf,
    /// Optional checksum file; defaults to <artifact>.sha256.
    #[arg(long)]
    checksum: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct RollbackArgs {
    release: Option<String>,
}

#[derive(Args, Debug)]
struct LogArgs {
    #[arg(long, short = 'f')]
    follow: bool,
    #[arg(long)]
    since: Option<String>,
    #[arg(long, short = 'n')]
    lines: Option<u32>,
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    #[cfg(windows)]
    if crate::platform::HostPlatform::current() == crate::platform::HostPlatform::Windows {
        return run_windows(cli.command);
    }
    run_linux(cli.command)
}

fn run_linux(command: Command) -> Result<()> {
    let runner = ProcessCommandRunner;
    let paths = RipuhPaths::production();
    let registry = AppRegistry::new(paths.clone());
    let services = PrivilegedServiceManager::production(&runner, &paths);
    let manager = AppManager::new(registry.clone(), services);
    let privileged = PrivilegedClient::production(&runner, &paths);

    match command {
        Command::Version => println!("ripuh {}", crate::VERSION),
        Command::Install(args) => run_install(args, &runner)?,
        Command::Uninstall(args) => {
            Uninstaller::production(&runner).uninstall(UninstallOptions { purge: args.purge })?;
        }
        Command::Doctor => run_doctor_command(&runner, &paths)?,
        Command::List => print_list(manager.list()?),
        Command::Add(args) => run_add(args, &paths, &privileged)?,
        Command::Template { app } => print_template(&paths, &AppName::parse(app)?)?,
        Command::Preflight(args) => preflight(&registry, args)?,
        Command::Configure(args) => {
            let name = AppName::parse(args.app)?;
            if args.environment_from.is_some() { return Err(RipuhError::Validation("environment changes are not supported by config edit".into())); }
            let raw = read_config_file(&name, &args.from)?;
            privileged.configure_app(&raw)?;
            println!("updated {name}; restart explicitly to apply runtime changes");
        }
        Command::Remove(args) => {
            let name = AppName::parse(args.app)?;
            // Fail early without prompting for sudo when the app does not exist.
            registry.load(&name)?;
            privileged.remove_app(name.as_str())?;
            println!("removed {name}");
        }
        Command::Hooks(args) => run_hooks(args, &paths, &privileged)?,
        Command::DeployKeys(args) => run_deploy_keys(args, &paths, &privileged)?,
        Command::Updater(args) => match args.command {
            // Ingress directories remain private to deploy/updater. Status crosses the
            // same constrained helper instead of weakening filesystem permissions.
            UpdaterCommand::Status => privileged.updater_status()?,
            UpdaterCommand::Process => privileged.updater_process()?,
        },
        Command::Edge(args) => run_edge(args, &paths, &runner, &privileged)?,
        Command::App(args) => run_app_command(args, &paths, &registry, &manager, &privileged)?,
    }
    Ok(())
}

fn run_install<R: CommandRunner>(args: InstallArgs, runner: &R) -> Result<()> {
    let installer = Installer::production(runner);
    match args.module.as_deref() {
        None => installer.install(&InstallOptions {
            deploy_authorized_key: args.deploy_authorized_key,
            deploy_identity: args.deploy_identity,
            skip_system_upgrade: args.skip_system_upgrade,
            non_interactive: args.non_interactive,
            nginx: args.nginx || args.auto_tls,
            auto_tls: args.auto_tls,
            tls_email: args.email,
        }),
        Some("edge") | Some("nginx") => installer.install_nginx_module(),
        Some("auto-tls") => {
            let email = args.email.as_deref().ok_or_else(|| {
                RipuhError::Validation("`ripuh install auto-tls` requires --email".to_owned())
            })?;
            installer.install_auto_tls_module(email)
        }
        Some(other) => Err(RipuhError::Validation(format!(
            "unknown install module '{other}'; expected edge or auto-tls"
        ))),
    }
}

fn run_doctor_command<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<()> {
    let report = run_doctor(runner, paths)?;
    for check in &report.checks {
        let label = match check.level {
            CheckLevel::Ok => "OK",
            CheckLevel::Warn => "WARN",
            CheckLevel::Error => "ERROR",
        };
        println!("[{label}] {}", check.message);
    }
    println!();

    if report.healthy() {
        println!("Result: healthy");
        Ok(())
    } else {
        println!("Result: errors detected");
        Err(RipuhError::Message(
            "ripuh doctor found host consistency errors".to_owned(),
        ))
    }
}

fn run_add<R: CommandRunner>(
    args: AddArgs,
    paths: &RipuhPaths,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let environment = args.environment_from.as_deref().map(read_environment_file).transpose()?;
    let raw = build_add_config(paths, args)?;

    // Validate before asking for sudo. ripuh-priv repeats validation after crossing
    // the privilege boundary and never trusts this preflight as authority.
    let validated = ValidationPolicy::production(paths).validate(raw.clone())?;
    if validated.name.as_str() != raw.name {
        return Err(RipuhError::Validation(
            "application name changed during validation".to_owned(),
        ));
    }

    if let Some(environment) = environment { privileged.install_app_with_environment(&raw, environment)?; } else { privileged.install_app(&raw)?; }
    println!("registered {}", validated.name);
    Ok(())
}

fn run_deploy_keys<R: CommandRunner>(
    args: DeployKeysArgs,
    paths: &RipuhPaths,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    match args.command {
        DeployKeysCommand::List => {
            let keys = DeployKeyRegistry::new(paths.clone()).list()?;
            if keys.is_empty() {
                println!("no deployment identities authorised");
            }
            for key in keys {
                println!("{:<24} {}", key.identity, key.key_type);
            }
        }
        DeployKeysCommand::Add {
            identity,
            public_key,
        } => {
            let identity = DeployIdentityName::parse(identity)?;
            let bytes = fs::read(&public_key)
                .map_err(|error| crate::error::io_error(&public_key, error))?;
            privileged.deploy_key_add(&identity, bytes)?;
            println!("authorised deployment identity {identity}");
        }
        DeployKeysCommand::Remove { identity } => {
            let identity = DeployIdentityName::parse(identity)?;
            privileged.deploy_key_remove(&identity)?;
            println!("removed deployment identity {identity}");
        }
    }
    Ok(())
}

fn run_edge<R: CommandRunner>(
    args: EdgeArgs,
    paths: &RipuhPaths,
    runner: &R,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let registry = EdgeRouteRegistry::new(paths.clone());
    match args.command {
        EdgeCommand::Status => {
            let status = EdgeManager::new(runner, paths.clone()).status()?;
            println!(
                "Nginx module:    {}",
                installed_label(status.nginx_installed)
            );
            println!(
                "Nginx service:   {}",
                if status.nginx_active {
                    "active"
                } else {
                    "inactive"
                }
            );
            println!(
                "Auto TLS module: {}",
                installed_label(status.auto_tls_installed)
            );
            println!("Routes:          {}", status.routes);
        }
        EdgeCommand::Routes => {
            let routes = registry.list()?;
            if routes.is_empty() {
                println!("no edge routes configured");
            }
            for route in routes {
                println!(
                    "{:<36} {:<20} {:<6} {}",
                    route.host, route.app, route.tls, route.upstream
                );
            }
        }
        EdgeCommand::Route { command } => match command {
            EdgeRouteCommand::Add(args) => put_edge_route(args, false, privileged)?,
            EdgeRouteCommand::Edit(args) => put_edge_route(args, true, privileged)?,
            EdgeRouteCommand::Show { host } => {
                let route = registry.load(&EdgeHost::parse(host)?)?;
                print!("{}", toml::to_string_pretty(&route.to_raw())?);
            }
            EdgeRouteCommand::Remove { host } => {
                let host = EdgeHost::parse(host)?;
                privileged.edge_route_remove(&host)?;
                println!("removed edge route {host}");
            }
        },
        EdgeCommand::Test => privileged.edge_test()?,
        EdgeCommand::Reload => privileged.edge_reload()?,
        EdgeCommand::Tls { command } => match command {
            EdgeTlsCommand::Issue { host } => {
                let host = EdgeHost::parse(host)?;
                privileged.edge_tls_issue(&host)?;
                println!("certificate ready for {host}");
            }
            EdgeTlsCommand::Renew { dry_run } => privileged.edge_tls_renew(dry_run)?,
        },
    }
    Ok(())
}

fn installed_label(installed: bool) -> &'static str {
    if installed {
        "installed"
    } else {
        "not installed"
    }
}

fn put_edge_route<R: CommandRunner>(
    args: EdgeRouteArgs,
    replace: bool,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let host = EdgeHost::parse(args.host)?;
    let app = AppName::parse(args.app)?;
    let route = RawEdgeRoute {
        schema: 1,
        host: host.to_string(),
        app: app.to_string(),
        upstream: args.upstream,
        tls: TlsMode::parse(&args.tls)?,
    };
    privileged.edge_route_put(&route, replace)?;
    println!(
        "{} edge route {host}",
        if replace { "updated" } else { "added" }
    );
    Ok(())
}

fn run_app_command<S: crate::platform::ServiceManager, R: CommandRunner>(
    args: Vec<OsString>,
    paths: &RipuhPaths,
    registry: &AppRegistry,
    manager: &AppManager<S>,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let invocation =
        AppInvocation::try_parse_from(std::iter::once(OsString::from("ripuh-app")).chain(args))
            .map_err(|error| RipuhError::Message(error.to_string()))?;
    let name = AppName::parse(invocation.app)?;

    match invocation.command {
        AppCommand::Config => print!("{}", registry.raw_text(&name)?),
        AppCommand::Validate => {
            let config = registry.load(&name)?;
            println!("{}: valid", config.name);
        }
        AppCommand::Status => {
            let runtime = AppStateStore::new(paths.clone()).load(&name)?;
            print_status(manager.status(&name)?, runtime);
        }
        AppCommand::Start => {
            manager.start(&name)?;
            println!("started {name}");
        }
        AppCommand::Stop => {
            manager.stop(&name)?;
            println!("stopped {name}");
        }
        AppCommand::Restart => {
            manager.restart(&name)?;
            println!("restarted {name}");
        }
        AppCommand::Logs(args) => manager.logs(
            &name,
            &LogOptions {
                follow: args.follow,
                since: args.since,
                lines: args.lines,
            },
        )?,
        AppCommand::Enable => privileged.service_action("enable", name.as_str())?,
        AppCommand::Disable => privileged.service_action("disable", name.as_str())?,
        AppCommand::Deploy(args) => run_manual_deploy(&name, args, privileged)?,
        AppCommand::Releases => {
            let app = registry.load(&name)?;
            let releases = ReleaseStore::list(&app)?;
            if releases.is_empty() {
                println!("no releases installed");
            }
            for release in releases {
                println!(
                    "{}{}",
                    if release.current { "* " } else { "  " },
                    release.id
                );
            }
        }
        AppCommand::Rollback(args) => {
            let release = args.release.map(ReleaseId::parse).transpose()?;
            privileged.rollback(name.as_str(), release.as_ref())?;
            println!("rollback requested for {name}");
        }
        AppCommand::Version { command } => match command {
            VersionCommand::List => privileged.report_versions(name.as_str(), true)?,
            VersionCommand::Current => privileged.report_versions(name.as_str(), false)?,
            VersionCommand::Set { release, restart_now } => {
                let release = ReleaseId::parse(release)?;
                privileged.set_version(name.as_str(), &release, restart_now)?;
                print_version_selected(&release, restart_now);
            }
        },
        AppCommand::Prune => {
            privileged.prune(name.as_str())?;
            println!("pruned releases for {name}");
        }
    }
    Ok(())
}

fn run_manual_deploy<R: CommandRunner>(
    name: &AppName,
    args: DeployArgs,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let artifact = ArtifactName::from_archive_path(&args.artifact)?;
    if artifact.app != *name {
        return Err(RipuhError::Validation(format!(
            "artifact belongs to '{}' not '{}'",
            artifact.app, name
        )));
    }

    let checksum_path = args
        .checksum
        .unwrap_or_else(|| checksum_path_for(&args.artifact));
    let checksum = read_checksum_file(&checksum_path)?;
    privileged.deploy_artifact(name.as_str(), &artifact, &checksum, &args.artifact)?;
    println!("deployed {}", artifact.release);
    Ok(())
}

fn build_add_config(paths: &RipuhPaths, args: AddArgs) -> Result<RawAppConfig> {
    let name = AppName::parse(args.app.clone())?;
    if let Some(from) = args.from {
        if args.entrypoint.is_some()
            || args.description.is_some()
            || args.install_root.is_some()
            || args.environment_file.is_some()
            || args.keep_releases.is_some()
        {
            return Err(RipuhError::Message(
                "--from cannot be combined with explicit application fields".to_owned(),
            ));
        }

        return read_config_file(&name, &from);
    }

    let entrypoint = args.entrypoint.ok_or_else(|| {
        RipuhError::Message("--entrypoint is required unless --from is used".to_owned())
    })?;
    let service_user = name.service_user_name();
    Ok(RawAppConfig {
        schema: 1,
        name: name.to_string(),
        description: args.description.unwrap_or_default(),
        install_root: args
            .install_root
            .unwrap_or_else(|| paths.apps_root.join(name.as_str())),
        entrypoint,
        service_user,
        environment_file: args
            .environment_file
            .unwrap_or_else(|| paths.env_dir.join(format!("{name}.env"))),
        keep_releases: args.keep_releases.unwrap_or(5),
        health: None,
    })
}

fn read_environment_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    let text = String::from_utf8(bytes).map_err(|_| RipuhError::Validation("environment must be UTF-8".into()))?;
    crate::app::validate_environment_input(&text)?;
    Ok(text)
}

fn read_config_file(name: &AppName, path: &Path) -> Result<RawAppConfig> {
    use std::io::Read;
    let mut text = String::new();
    fs::File::open(path)?.take(1024 * 1024 + 1).read_to_string(&mut text)?;
    if text.len() > 1024 * 1024 {
        return Err(RipuhError::Validation("configuration exceeds 1 MiB".into()));
    }
    let raw: RawAppConfig = toml::from_str(&text)?;
    if raw.name != name.as_str() {
        return Err(RipuhError::Validation(format!("configuration name '{}' does not match '{name}'", raw.name)));
    }
    raw.reject_retired_health()?;
    Ok(raw)
}

fn print_template(paths: &RipuhPaths, name: &AppName) -> Result<()> {
    let raw = RawAppConfig {
        schema: 1, name: name.to_string(), description: String::new(),
        install_root: paths.apps_root.join(name.as_str()),
        entrypoint: PathBuf::from(if paths.platform == crate::platform::HostPlatform::Windows { format!("{name}.exe") } else { name.to_string() }),
        service_user: name.service_user_name(),
        environment_file: paths.env_dir.join(format!("{name}.env")),
        keep_releases: 5, health: None,
    };
    print!("{}", toml::to_string_pretty(&raw)?);
    Ok(())
}

fn preflight(registry: &AppRegistry, args: ConfigFileArgs) -> Result<()> {
    let name = AppName::parse(args.app)?;
    let raw = read_config_file(&name, &args.from)?;
    if let Some(path) = args.environment_from.as_deref() {
        if args.edit { return Err(RipuhError::Validation("environment changes are not supported by config edit".into())); }
        read_environment_file(path)?;
    }
    let config = if args.edit { registry.validate_edit(raw)? } else { registry.validate_new(raw)? };
    print!("{}", toml::to_string_pretty(&config.to_raw())?);
    Ok(())
}

fn print_list(statuses: Vec<crate::app::AppStatus>) {
    println!("{:<24} {:<12} {:<12} SERVICE", "APP", "STATE", "ENABLED");
    for status in statuses {
        let enabled = if status.service.unit_file_state.is_empty() {
            "unknown"
        } else {
            &status.service.unit_file_state
        };
        println!(
            "{:<24} {:<12} {:<12} {}",
            status.config.name,
            status.service.display_state(),
            enabled,
            display_service_name(&status.config),
        );
    }
}

fn print_version_selected(release: &ReleaseId, restart_now: bool) {
    if restart_now { println!("Selected {release} and completed native restart transaction"); }
    else { println!("Selected {release} for the next service start (no restart requested)"); }
}

fn print_status(status: crate::app::AppStatus, runtime: crate::deployment::AppRuntimeState) {
    let sub_state = if status.service.sub_state.is_empty() {
        "-"
    } else {
        &status.service.sub_state
    };
    let enabled = if status.service.unit_file_state.is_empty() {
        "unknown"
    } else {
        &status.service.unit_file_state
    };
    let pid = status
        .service
        .main_pid
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_owned());

    println!("Application:    {}", status.config.name);
    println!("Service:        {}", display_service_name(&status.config));
    println!("State:          {}", status.service.display_state());
    println!("Sub-state:      {sub_state}");
    println!("Enabled:        {enabled}");
    println!("PID:            {pid}");
    println!("Install root:   {}", status.config.install_root.display());
    match crate::deployment::ReleaseStore::launch_directory(&status.config) {
        Ok(path) => println!("Selected dir:   {}", path.display()),
        Err(error) => println!("Selected dir:   unavailable ({error})"),
    }
    println!("Entrypoint:     {}", status.config.entrypoint.display());
    println!(
        "Current:        {}",
        crate::deployment::ReleaseStore::current_release(&status.config).map(|id| id.map_or_else(|| "-".to_owned(), |id| id.to_string())).unwrap_or_else(|_| "unknown".to_owned())
    );
    println!(
        "Previous:       {}",
        runtime.previous_release.as_deref().unwrap_or("-")
    );
    println!(
        "Last deploy:    {}",
        runtime.last_deployment_status.as_deref().unwrap_or("-")
    );
    println!(
        "Degraded:       {}",
        if runtime.degraded { "YES" } else { "no" }
    );
    if let Some(message) = runtime.message {
        println!("Deploy message: {message}");
    }
}

fn checksum_path_for(artifact: &Path) -> PathBuf {
    let mut value = artifact.as_os_str().to_os_string();
    value.push(".sha256");
    PathBuf::from(value)
}

fn run_hooks<R: CommandRunner>(
    args: HooksArgs,
    paths: &RipuhPaths,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let registry = HookRegistry::new(paths.clone());
    match args.command {
        HooksCommand::List => {
            println!(
                "{:<38} {:<24} {:<18} {:<7} ENABLED",
                "ID", "EVENT", "APP", "ORDER"
            );
            for hook in registry.list()? {
                let app = hook
                    .app
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "*".to_owned());
                println!(
                    "{:<38} {:<24} {:<18} {:<7} {}",
                    hook.id, hook.event, app, hook.order, hook.enabled
                );
            }
        }
        HooksCommand::Show { id } => {
            let hook = registry.load(&HookId::parse(id)?)?;
            print!("{}", toml::to_string_pretty(&hook.to_raw())?);
        }
        HooksCommand::Add {
            script,
            event,
            app,
            order,
            timeout,
        } => {
            let metadata =
                fs::metadata(&script).map_err(|error| crate::error::io_error(&script, error))?;
            if !metadata.is_file() {
                return Err(RipuhError::Validation(
                    "hook source must be a regular file".to_owned(),
                ));
            }
            let bytes =
                fs::read(&script).map_err(|error| crate::error::io_error(&script, error))?;
            let app = app.map(AppName::parse).transpose()?;
            let mut argv = vec![
                OsString::from("add"),
                OsString::from(event),
                OsString::from("--order"),
                OsString::from(order.to_string()),
                OsString::from("--timeout"),
                OsString::from(timeout.to_string()),
            ];
            if let Some(app) = app {
                argv.push(OsString::from("--app"));
                argv.push(OsString::from(app.as_str()));
            }
            let output = privileged.hook_operation(argv, Some(bytes), false)?;
            println!("{}", output.stdout_string());
        }
        HooksCommand::Remove { id } => {
            privileged.hook_operation(["remove", id.as_str()], None, true)?;
        }
        HooksCommand::Enable { id } => {
            privileged.hook_operation(["enable", id.as_str()], None, true)?;
        }
        HooksCommand::Disable { id } => {
            privileged.hook_operation(["disable", id.as_str()], None, true)?;
        }
        HooksCommand::Test { id } => {
            privileged.hook_operation(["test", id.as_str()], None, true)?;
        }
    }
    Ok(())
}

fn display_service_name(app: &crate::app::AppConfig) -> String {
    if cfg!(windows) {
        crate::platform::windows::service_name(&app.name)
    } else {
        app.service_name()
    }
}

#[cfg(windows)]
fn run_windows(command: Command) -> Result<()> {
    use crate::platform::windows::{broker, protocol::Operation, scm::WindowsServiceManager};
    let runner = ProcessCommandRunner;
    let paths = RipuhPaths::production();
    let registry = AppRegistry::new(paths.clone());
    let manager = AppManager::new(registry.clone(), WindowsServiceManager::new(&paths));
    let unsupported = |milestone: &str| {
        RipuhError::UnsupportedPlatform(format!(
            "Windows support for this operation is planned for {milestone}"
        ))
    };
    match command {
        Command::Version => println!("ripuh {}", crate::VERSION),
        Command::Install(args) => run_install(args, &runner)?,
        Command::Uninstall(args) => {
            Uninstaller::production(&runner).uninstall(UninstallOptions { purge: args.purge })?
        }
        Command::Doctor => run_doctor_command(&runner, &paths)?,
        Command::List => print_list(manager.list()?),
        Command::Add(args) => {
            if args.environment_from.is_some() { return Err(unsupported("W6 remote administration parity")); }
            let raw = build_add_config(&paths, args)?;
            let name = raw.name.clone();
            broker::request(&paths, Operation::Register(Box::new(raw)))?;
            println!("registered {name}; deploy an artifact before starting");
        }
        Command::Template { app } => print_template(&paths, &AppName::parse(app)?)?,
        Command::Preflight(args) => preflight(&registry, args)?,
        Command::Configure(_) => return Err(unsupported("W6 remote administration parity")),
        Command::Remove(args) => {
            let name = AppName::parse(args.app)?;
            broker::request(&paths, Operation::Remove(name.to_string()))?;
            println!("removed {name}; application files retained");
        }
        Command::Hooks(_) => return Err(unsupported("W7")),
        Command::DeployKeys(_) => return Err(unsupported("W6")),
        Command::Updater(_) => return Err(unsupported("W5")),
        Command::Edge(_) => return Err(unsupported("W8")),
        Command::App(args) => {
            let invocation = AppInvocation::try_parse_from(
                std::iter::once(OsString::from("ripuh-app")).chain(args),
            )
            .map_err(|e| RipuhError::Message(e.to_string()))?;
            let name = AppName::parse(invocation.app)?;
            match invocation.command {
                AppCommand::Config => print!("{}", registry.raw_text(&name)?),
                AppCommand::Validate => {
                    registry.load(&name)?;
                    println!("{name}: valid");
                }
                AppCommand::Status => print_status(
                    manager.status(&name)?,
                    AppStateStore::new(paths).load(&name)?,
                ),
                AppCommand::Enable | AppCommand::Disable => return Err(unsupported("W6 remote administration parity")),
                AppCommand::Start | AppCommand::Stop | AppCommand::Restart => {
                    let operation = match invocation.command {
                        AppCommand::Start => Operation::Start(name.to_string()),
                        AppCommand::Stop => Operation::Stop(name.to_string()),
                        AppCommand::Restart => Operation::Restart(name.to_string()),
                        _ => unreachable!(),
                    };
                    broker::request(&paths, operation)?;
                }
                AppCommand::Logs(_) => return Err(unsupported("W7")),
                AppCommand::Deploy(args) => {
                    let checksum = read_checksum_file(
                        &args
                            .checksum
                            .unwrap_or_else(|| checksum_path_for(&args.artifact)),
                    )?;
                    crate::platform::windows::deployment::submit(
                        &paths,
                        &name,
                        &args.artifact,
                        &checksum,
                    )?;
                    println!("deployed {name}");
                }
                AppCommand::Releases => {
                    let releases = ReleaseStore::list(&registry.load(&name)?)?;
                    if releases.is_empty() {
                        println!("no releases installed");
                    }
                    for release in releases {
                        println!(
                            "{}{}",
                            if release.current { "* " } else { "  " },
                            release.id
                        );
                    }
                }
                AppCommand::Rollback(args) => {
                    let release = args
                        .release
                        .map(ReleaseId::parse)
                        .transpose()?
                        .map(|id| id.to_string());
                    broker::request(
                        &paths,
                        Operation::Rollback {
                            app: name.to_string(),
                            release,
                        },
                    )?;
                    println!("rollback requested for {name}");
                }
                AppCommand::Version { command } => match command {
                    VersionCommand::Set { release, restart_now } => {
                        let release = ReleaseId::parse(release)?;
                        broker::request(&paths, Operation::SetVersion { app: name.to_string(), release: release.to_string(), restart_now })?;
                        print_version_selected(&release, restart_now);
                    }
                    other => {
                        let _lock = crate::util::lock::FileLock::acquire(paths.locks_dir.join(format!("app-{name}.lock")))?;
                        let app = registry.load(&name)?;
                        let state = AppStateStore::new(paths.clone()).load(&name)?;
                        crate::deployment::selection::print_versions(&app, &WindowsServiceManager::new(&paths), state.previous_release.as_deref(), matches!(other, VersionCommand::List))?;
                    }
                },
                AppCommand::Prune => {
                    broker::request(&paths, Operation::Prune(name.to_string()))?;
                    println!("pruned releases for {name}");
                }
            }
        }
    }
    Ok(())
}
