use crate::app::{AppManager, AppName, AppRegistry, RawAppConfig, ValidationPolicy};
use crate::config::RipuhPaths;
use crate::doctor::{run_doctor, CheckLevel};
use crate::deployment::{read_checksum_file, AppStateStore, ArtifactName, HealthChecker, HttpHealthChecker, ReleaseId, ReleaseStore};
use crate::error::{Result, RipuhError};
use crate::platform::LogOptions;
use crate::privilege::{PrivilegedClient, PrivilegedServiceManager};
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
    /// Inspect the host and RIPUH configuration without changing it.
    Doctor,
    /// List registered applications and systemd state.
    List,
    /// Register an existing application and install its systemd unit.
    Add(AddArgs),
    /// Remove an application registration and generated systemd unit.
    Remove(RemoveArgs),
    /// Application command in the form: ripuh <app> <command>
    #[command(external_subcommand)]
    App(Vec<OsString>),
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
