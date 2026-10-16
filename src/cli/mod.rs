use crate::app::{AppManager, AppName, AppRegistry, RawAppConfig, ValidationPolicy};
use crate::config::RipuhPaths;
use crate::doctor::{run_doctor, CheckLevel};
use crate::deployment::{read_checksum_file, AppStateStore, ArtifactName, HealthChecker, HttpHealthChecker, ReleaseId, ReleaseStore};
use crate::deploy_keys::{DeployIdentityName, DeployKeyRegistry};
use crate::edge::{EdgeHost, EdgeManager, EdgeRouteRegistry, RawEdgeRoute, TlsMode};
use crate::error::{Result, RipuhError};
use crate::hooks::{HookId, HookRegistry};
use crate::install::{InstallOptions, Installer};
use crate::platform::LogOptions;
use crate::privilege::{PrivilegedClient, PrivilegedServiceManager};
use crate::uninstall::{UninstallOptions, Uninstaller};
use crate::util::command::ProcessCommandRunner;
use clap::{Args, Parser, Subcommand};
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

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
    /// Bootstrap or repair a supported Ubuntu host.
    Install(InstallArgs),
    /// Remove the RIPUH control plane, optionally purging managed state.
    Uninstall(UninstallArgs),
    /// Inspect the host and RIPUH configuration without changing it.
    Doctor,
    /// List registered applications and systemd state.
    List,
    /// Register an existing application and install its systemd unit.
    Add(AddArgs),
    /// Remove an application registration and generated systemd unit.
    Remove(RemoveArgs),
    /// Manage trusted host-side lifecycle hooks.
    Hooks(HooksArgs),
    /// Manage named public keys authorised for restricted artifact uploads.
    DeployKeys(DeployKeysArgs),
    /// Inspect or run the automatic artifact updater.
    Updater(UpdaterArgs),
    /// Manage first-class Nginx edge routes and automatic TLS.
    Edge(EdgeArgs),
    /// Application command in the form: ripuh <app> <command>
    #[command(external_subcommand)]
    App(Vec<OsString>),
}

#[derive(Args, Debug)]
struct InstallArgs {
    /// Optional module-only install: nginx or auto-tls.
    module: Option<String>,
    #[arg(long)] deploy_authorized_key: Option<PathBuf>,
    #[arg(long)] deploy_identity: Option<String>,
    #[arg(long)] skip_system_upgrade: bool,
    #[arg(long)] non_interactive: bool,
    /// Install the optional Nginx edge module during base bootstrap.
    #[arg(long)] nginx: bool,
    /// Install automatic TLS during base bootstrap (implies Nginx).
    #[arg(long)] auto_tls: bool,
    /// ACME account email for auto-tls.
    #[arg(long, alias = "tls-email")] email: Option<String>,
}

#[derive(Args, Debug)]
struct UninstallArgs {
    /// Also stop/remove managed app units and delete RIPUH config, releases and state.
    #[arg(long)] purge: bool,
}

#[derive(Args, Debug)]
struct AddArgs {
    app: String,
    /// Load the application definition from TOML. The name must match <app>.
    #[arg(long)]
    from: Option<PathBuf>,
    /// Relative executable path beneath <install-root>/current.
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
struct RemoveArgs { app: String }

#[derive(Args, Debug)]
struct UpdaterArgs { #[command(subcommand)] command: UpdaterCommand }
#[derive(Subcommand, Debug)]
enum UpdaterCommand { Status, Process }

#[derive(Args, Debug)]
struct EdgeArgs { #[command(subcommand)] command: EdgeCommand }
#[derive(Subcommand, Debug)]
enum EdgeCommand {
    Status,
    Routes,
    Route { #[command(subcommand)] command: EdgeRouteCommand },
    Test,
    Reload,
    Tls { #[command(subcommand)] command: EdgeTlsCommand },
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
    #[arg(long)] app: String,
    #[arg(long)] upstream: String,
    #[arg(long, default_value = "none")] tls: String,
}
#[derive(Subcommand, Debug)]
enum EdgeTlsCommand { Issue { host: String }, Renew { #[arg(long)] dry_run: bool } }


#[derive(Args, Debug)]
struct DeployKeysArgs { #[command(subcommand)] command: DeployKeysCommand }
#[derive(Subcommand, Debug)]
enum DeployKeysCommand {
    List,
    Add { identity: String, public_key: PathBuf },
    Remove { identity: String },
}

#[derive(Args, Debug)]
struct HooksArgs { #[command(subcommand)] command: HooksCommand }

#[derive(Subcommand, Debug)]
enum HooksCommand {
    List,
    Show { id: String },
    Add { script: PathBuf, #[arg(long)] event: String, #[arg(long)] app: Option<String>, #[arg(long, default_value_t = 0)] order: i32, #[arg(long, default_value_t = 30)] timeout: u32 },
    Remove { id: String },
    Enable { id: String },
    Disable { id: String },
    Test { id: String },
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
    /// Run the configured local health check immediately.
    Health,
    /// Deploy a validated .tar.gz artifact and activate its immutable release.
    Deploy(DeployArgs),
    /// List installed immutable releases.
    Releases,
    /// Activate a previous or explicitly named release.
    Rollback(RollbackArgs),
    /// Apply release-retention policy immediately.
    Prune,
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
    let runner = ProcessCommandRunner;
    let paths = RipuhPaths::production();
    let registry = AppRegistry::new(paths.clone());
    let services = PrivilegedServiceManager::production(&runner, &paths);
    let manager = AppManager::new(registry.clone(), services);
    let privileged = PrivilegedClient::production(&runner, &paths);

    match cli.command {
        Command::Version => println!("ripuh {}", crate::VERSION),
        Command::Install(args) => {
            let installer = Installer::production(&runner);
            match args.module.as_deref() {
                None => installer.install(&InstallOptions {
                    deploy_authorized_key: args.deploy_authorized_key,
                    deploy_identity: args.deploy_identity,
                    skip_system_upgrade: args.skip_system_upgrade,
                    non_interactive: args.non_interactive,
                    nginx: args.nginx || args.auto_tls,
                    auto_tls: args.auto_tls,
                    tls_email: args.email,
                })?,
                Some("nginx") => installer.install_nginx_module()?,
                Some("auto-tls") => {
                    let email = args.email.as_deref().ok_or_else(|| RipuhError::Validation("`ripuh install auto-tls` requires --email".to_owned()))?;
                    installer.install_auto_tls_module(email)?;
                }
                Some(other) => return Err(RipuhError::Validation(format!("unknown install module '{other}'; expected nginx or auto-tls"))),
            }
        },
        Command::Uninstall(args) => Uninstaller::production(&runner).uninstall(UninstallOptions { purge: args.purge })?,
        Command::Doctor => {
            let report = run_doctor(&runner, &paths)?;
            for check in &report.checks {
                let label = match check.level {
                    CheckLevel::Ok => "OK",
                    CheckLevel::Warn => "WARN",
                    CheckLevel::Error => "ERROR",
                };
                println!("[{label}] {}", check.message);
            }
            println!();
            if report.healthy() { println!("Result: healthy"); } else { println!("Result: errors detected"); }
        }
        Command::List => print_list(manager.list()?),
        Command::Add(args) => {
            let raw = build_add_config(&paths, args)?;
            // Validate before asking for sudo. ripuh-priv repeats validation against trusted paths.
            let validated = ValidationPolicy::production(&paths).validate(raw.clone())?;
            if validated.name.as_str() != raw.name {
                return Err(RipuhError::Validation("application name changed during validation".to_owned()));
            }
            privileged.install_app(&raw)?;
            println!("registered {}", validated.name);
        }
        Command::Hooks(args) => run_hooks(args, &paths, &privileged)?,
        Command::DeployKeys(args) => match args.command {
            DeployKeysCommand::List => {
                let keys=DeployKeyRegistry::new(paths.clone()).list()?;
                if keys.is_empty(){println!("no deployment identities authorised");}
                for key in keys { println!("{:<24} {}", key.identity, key.key_type); }
            }
            DeployKeysCommand::Add{identity,public_key} => {
                let identity=DeployIdentityName::parse(identity)?;
                let bytes=fs::read(&public_key).map_err(|e|crate::error::io_error(&public_key,e))?;
                privileged.deploy_key_add(&identity,bytes)?;
                println!("authorised deployment identity {identity}");
            }
            DeployKeysCommand::Remove{identity} => {
                let identity=DeployIdentityName::parse(identity)?;
                privileged.deploy_key_remove(&identity)?;
                println!("removed deployment identity {identity}");
            }
        },
        Command::Updater(args) => match args.command {
            // Ingress directories stay private to deploy/updater; status crosses the same
            // constrained helper boundary rather than weakening directory permissions.
            UpdaterCommand::Status => privileged.updater_status()?,
            UpdaterCommand::Process => privileged.updater_process()?,
        },
        Command::Edge(args) => run_edge(args, &paths, &runner, &privileged)?,
        Command::Remove(args) => {
            let name = AppName::parse(args.app)?;
            // Fail early without prompting for sudo when the app does not exist.
            registry.load(&name)?;
            privileged.remove_app(name.as_str())?;
            println!("removed {name}");
        }
        Command::App(args) => run_app_command(args, &paths, &registry, &manager, &privileged)?,
    }
    Ok(())
}

fn run_edge<R: crate::util::command::CommandRunner>(
    args: EdgeArgs,
    paths: &RipuhPaths,
    runner: &R,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let registry = EdgeRouteRegistry::new(paths.clone());
    match args.command {
        EdgeCommand::Status => {
            let status = EdgeManager::new(runner, paths.clone()).status()?;
            println!("Nginx module:    {}", if status.nginx_installed { "installed" } else { "not installed" });
            println!("Nginx service:   {}", if status.nginx_active { "active" } else { "inactive" });
            println!("Auto TLS module: {}", if status.auto_tls_installed { "installed" } else { "not installed" });
            println!("Routes:          {}", status.routes);
        }
        EdgeCommand::Routes => {
            let routes = registry.list()?;
            if routes.is_empty() { println!("no edge routes configured"); }
            for route in routes { println!("{:<36} {:<20} {:<6} {}", route.host, route.app, route.tls, route.upstream); }
        }
        EdgeCommand::Route { command } => match command {
            EdgeRouteCommand::Add(a) => put_edge_route(a, false, privileged)?,
            EdgeRouteCommand::Edit(a) => put_edge_route(a, true, privileged)?,
            EdgeRouteCommand::Show { host } => {
                let route = registry.load(&EdgeHost::parse(host)?)?;
                print!("{}", toml::to_string_pretty(&route.to_raw())?);
            }
            EdgeRouteCommand::Remove { host } => {
                let host = EdgeHost::parse(host)?; privileged.edge_route_remove(&host)?; println!("removed edge route {host}");
            }
        },
        EdgeCommand::Test => privileged.edge_test()?,
        EdgeCommand::Reload => privileged.edge_reload()?,
        EdgeCommand::Tls { command } => match command {
            EdgeTlsCommand::Issue { host } => { let host=EdgeHost::parse(host)?; privileged.edge_tls_issue(&host)?; println!("certificate ready for {host}"); }
            EdgeTlsCommand::Renew { dry_run } => privileged.edge_tls_renew(dry_run)?,
        },
    }
    Ok(())
}

fn put_edge_route<R: crate::util::command::CommandRunner>(args: EdgeRouteArgs, replace: bool, privileged: &PrivilegedClient<R>) -> Result<()> {
    let host = EdgeHost::parse(args.host)?;
    let app = AppName::parse(args.app)?;
    let route = RawEdgeRoute { schema: 1, host: host.to_string(), app: app.to_string(), upstream: args.upstream, tls: TlsMode::parse(&args.tls)? };
    privileged.edge_route_put(&route, replace)?;
    println!("{} edge route {host}", if replace { "updated" } else { "added" });
    Ok(())
}

fn run_app_command<S: crate::platform::ServiceManager, R: crate::util::command::CommandRunner>(
    args: Vec<OsString>,
    _paths: &RipuhPaths,
    registry: &AppRegistry,
    manager: &AppManager<S>,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    let invocation = AppInvocation::try_parse_from(
        std::iter::once(OsString::from("ripuh-app")).chain(args.into_iter()),
    )
    .map_err(|e| RipuhError::Message(e.to_string()))?;
    let name = AppName::parse(invocation.app)?;

    match invocation.command {
        AppCommand::Config => print!("{}", registry.raw_text(&name)?),
        AppCommand::Validate => {
            let config = registry.load(&name)?;
            println!("{}: valid", config.name);
        }
        AppCommand::Status => print_status(manager.status(&name)?, AppStateStore::new(_paths.clone()).load(&name)?),
        AppCommand::Start => { manager.start(&name)?; println!("started {name}"); }
        AppCommand::Stop => { manager.stop(&name)?; println!("stopped {name}"); }
        AppCommand::Restart => { manager.restart(&name)?; println!("restarted {name}"); }
        AppCommand::Logs(args) => manager.logs(&name, &LogOptions {
            follow: args.follow, since: args.since, lines: args.lines,
        })?,
        AppCommand::Health => {
            let app = registry.load(&name)?;
            let result = HttpHealthChecker.check(&app)?;
            println!("{}: {}", if result.healthy { "healthy" } else { "unhealthy" }, result.message);
            if !result.healthy { return Err(RipuhError::Message(format!("{} health check failed", name))); }
        }
        AppCommand::Deploy(args) => {
            let artifact = ArtifactName::from_archive_path(&args.artifact)?;
            if artifact.app != name {
                return Err(RipuhError::Validation(format!("artifact belongs to '{}' not '{}'", artifact.app, name)));
            }
            let checksum_path = args.checksum.unwrap_or_else(|| checksum_path_for(&args.artifact));
            let checksum = read_checksum_file(&checksum_path)?;
            privileged.deploy_artifact(name.as_str(), &artifact, &checksum, &args.artifact)?;
            println!("deployed {}", artifact.release);
        }
        AppCommand::Releases => {
            let app = registry.load(&name)?;
            let releases = ReleaseStore::list(&app)?;
            if releases.is_empty() { println!("no releases installed"); }
            for release in releases {
                println!("{}{}", if release.current { "* " } else { "  " }, release.id);
            }
        }
        AppCommand::Rollback(args) => {
            let release = args.release.map(ReleaseId::parse).transpose()?;
            privileged.rollback(name.as_str(), release.as_ref())?;
            println!("rollback requested for {name}");
        }
        AppCommand::Prune => {
            privileged.prune(name.as_str())?;
            println!("pruned releases for {name}");
        }
    }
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
        let text = fs::read_to_string(&from).map_err(|e| crate::error::io_error(&from, e))?;
        let raw: RawAppConfig = toml::from_str(&text)?;
        if raw.name != name.as_str() {
            return Err(RipuhError::Validation(format!(
                "--from config name '{}' does not match command application '{}'",
                raw.name, name
            )));
        }
        return Ok(raw);
    }

    let entrypoint = args.entrypoint.ok_or_else(|| {
        RipuhError::Message("--entrypoint is required unless --from is used".to_owned())
    })?;
    let service_user = name.service_user_name();
    Ok(RawAppConfig {
        schema: 1,
        name: name.to_string(),
        description: args.description.unwrap_or_default(),
        install_root: args.install_root.unwrap_or_else(|| paths.apps_root.join(name.as_str())),
        entrypoint,
        service_user,
        environment_file: args.environment_file.unwrap_or_else(|| paths.env_dir.join(format!("{name}.env"))),
        keep_releases: args.keep_releases.unwrap_or(5),
        health: None,
    })
}

fn print_list(statuses: Vec<crate::app::AppStatus>) {
    println!("{:<24} {:<12} {:<12} {}", "APP", "STATE", "ENABLED", "SERVICE");
    for status in statuses {
        println!(
            "{:<24} {:<12} {:<12} {}",
            status.config.name,
            status.service.display_state(),
            if status.service.unit_file_state.is_empty() { "unknown" } else { &status.service.unit_file_state },
            status.config.service_name(),
        );
    }
}

fn print_status(status: crate::app::AppStatus, runtime: crate::deployment::AppRuntimeState) {
    println!("Application:    {}", status.config.name);
    println!("Service:        {}", status.config.service_name());
    println!("State:          {}", status.service.display_state());
    println!("Sub-state:      {}", if status.service.sub_state.is_empty() { "-" } else { &status.service.sub_state });
    println!("Enabled:        {}", if status.service.unit_file_state.is_empty() { "unknown" } else { &status.service.unit_file_state });
    println!("PID:            {}", status.service.main_pid.map(|v| v.to_string()).unwrap_or_else(|| "-".to_owned()));
    println!("Install root:   {}", status.config.install_root.display());
    println!("Working dir:    {}", status.config.working_directory().display());
    println!("Entrypoint:     {}", status.config.entrypoint.display());
    println!("Current:        {}", runtime.current_release.as_deref().unwrap_or("-"));
    println!("Previous:       {}", runtime.previous_release.as_deref().unwrap_or("-"));
    println!("Last deploy:    {}", runtime.last_deployment_status.as_deref().unwrap_or("-"));
    println!("Degraded:       {}", if runtime.degraded { "YES" } else { "no" });
    if let Some(message) = runtime.message { println!("Deploy message: {message}"); }
}


fn checksum_path_for(artifact: &std::path::Path) -> PathBuf {
    let mut value = artifact.as_os_str().to_os_string();
    value.push(".sha256");
    PathBuf::from(value)
}


fn run_hooks<R: crate::util::command::CommandRunner>(args: HooksArgs, paths: &RipuhPaths, privileged: &PrivilegedClient<R>) -> Result<()> {
    let registry=HookRegistry::new(paths.clone());
    match args.command {
        HooksCommand::List => {
            println!("{:<38} {:<24} {:<18} {:<7} {}", "ID","EVENT","APP","ORDER","ENABLED");
            for hook in registry.list()? { println!("{:<38} {:<24} {:<18} {:<7} {}",hook.id,hook.event,hook.app.as_ref().map(ToString::to_string).unwrap_or_else(||"*".to_owned()),hook.order,hook.enabled); }
        }
        HooksCommand::Show{id} => { let hook=registry.load(&HookId::parse(id)?)?; print!("{}",toml::to_string_pretty(&hook.to_raw())?); }
        HooksCommand::Add{script,event,app,order,timeout} => {
            let metadata=fs::metadata(&script).map_err(|e|crate::error::io_error(&script,e))?; if !metadata.is_file(){return Err(RipuhError::Validation("hook source must be a regular file".to_owned()));}
            let bytes=fs::read(&script).map_err(|e|crate::error::io_error(&script,e))?; let app=app.map(AppName::parse).transpose()?;
            let mut argv=vec![OsString::from("add"),OsString::from(event),OsString::from("--order"),OsString::from(order.to_string()),OsString::from("--timeout"),OsString::from(timeout.to_string())];
            if let Some(app)=app{argv.push(OsString::from("--app"));argv.push(OsString::from(app.as_str()));}
            let output=privileged.hook_operation(argv,Some(bytes),false)?; println!("{}",output.stdout_string());
        }
        HooksCommand::Remove{id} => { privileged.hook_operation(["remove",id.as_str()],None,true)?; }
        HooksCommand::Enable{id} => { privileged.hook_operation(["enable",id.as_str()],None,true)?; }
        HooksCommand::Disable{id} => { privileged.hook_operation(["disable",id.as_str()],None,true)?; }
        HooksCommand::Test{id} => { privileged.hook_operation(["test",id.as_str()],None,true)?; }
    }
    Ok(())
}
