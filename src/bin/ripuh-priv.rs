//! Constrained root helper for semantic RIPUH operations.
//!
//! The helper intentionally accepts validated identifiers and structured stdin rather than
//! arbitrary commands, systemd unit names, or filesystem destinations.

use clap::{Parser, Subcommand};
use ripuh::app::{AppName, RawAppConfig};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::deployment::{ArtifactName, ReleaseId};
use ripuh::edge::{EdgeHost, RawEdgeRoute};
use ripuh::hooks::HookId;
use ripuh::privilege::{PrivilegedOperations, ensure_running_as_root};
use ripuh::util::command::ProcessCommandRunner;
use std::io::Read;

#[derive(Parser, Debug)]
#[command(
    name = "ripuh-priv",
    about = "RIPUH constrained privileged helper",
    version = ripuh::VERSION
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    App {
        #[command(subcommand)]
        command: AppCommand,
    },
    Deployment {
        #[command(subcommand)]
        command: DeploymentCommand,
    },
    Updater {
        #[command(subcommand)]
        command: UpdaterCommand,
    },
    Hook {
        #[command(subcommand)]
        command: HookCommand,
    },
    DeployKey {
        #[command(subcommand)]
        command: DeployKeyCommand,
    },
    Edge {
        #[command(subcommand)]
        command: EdgeCommand,
    },
}

#[derive(Subcommand, Debug)]
enum ServiceCommand {
    Start { app: String },
    Stop { app: String },
    Restart { app: String },
    Enable { app: String },
    Disable { app: String },
}

#[derive(Subcommand, Debug)]
enum AppCommand {
    Install,
    Configure,
    InstallWithEnvironment,
    ReadEnvironment { app: String },
    ReplaceEnvironment { app: String },
    Remove { app: String },
}

#[derive(Subcommand, Debug)]
enum DeploymentCommand {
    Deploy {
        app: String,
        artifact: String,
        checksum: String,
    },
    Rollback {
        app: String,
        release: Option<String>,
    },
    SetVersion {
        app: String,
        release: String,
        #[arg(long)]
        restart_now: bool,
    },
    ReportVersions {
        app: String,
        #[arg(long)]
        list: bool,
    },
    Prune {
        app: String,
    },
}

#[derive(Subcommand, Debug)]
enum UpdaterCommand {
    Process,
    Status,
}

#[derive(Subcommand, Debug)]
enum DeployKeyCommand {
    Add { identity: String },
    Remove { identity: String },
}

#[derive(Subcommand, Debug)]
enum HookCommand {
    Add {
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

#[derive(Subcommand, Debug)]
enum EdgeCommand {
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
    Put {
        #[arg(long)]
        replace: bool,
    },
    Remove {
        host: String,
    },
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

fn main() {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_max_level(tracing::Level::WARN)
        .init();
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> ripuh::Result<()> {
    let cli = Cli::parse();
    let runner = ProcessCommandRunner;
    ensure_running_as_root(&runner)?;

    let hook_depth = std::env::var("RIPUH_HOOK_DEPTH")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0)
        .min(32);
    let operations = PrivilegedOperations::production(&runner, hook_depth);

    match cli.command {
        Command::Service { command } => {
            let (action, app) = match command {
                ServiceCommand::Start { app } => ("start", app),
                ServiceCommand::Stop { app } => ("stop", app),
                ServiceCommand::Restart { app } => ("restart", app),
                ServiceCommand::Enable { app } => ("enable", app),
                ServiceCommand::Disable { app } => ("disable", app),
            };
            operations.service_action(&AppName::parse(app)?, action)
        }
        Command::App { command } => run_app(command, &operations),
        Command::Deployment { command } => run_deployment(command, &operations),
        Command::Hook { command } => run_hook(command, &operations),
        Command::Updater { command } => run_updater(command, &operations),
        Command::DeployKey { command } => run_deploy_key(command, &operations),
        Command::Edge { command } => run_edge(command, &operations),
    }
}

fn run_app<R: ripuh::util::command::CommandRunner>(
    command: AppCommand,
    operations: &PrivilegedOperations<'_, R>,
) -> ripuh::Result<()> {
    match command {
        AppCommand::Install | AppCommand::Configure => {
            let mut input = String::new();
            std::io::stdin().take(1024 * 1024 + 1).read_to_string(&mut input)?;
            if input.len() > 1024 * 1024 { return Err(ripuh::RipuhError::Validation("configuration exceeds 1 MiB".into())); }
            let raw = toml::from_str::<RawAppConfig>(&input)?;
            if matches!(command, AppCommand::Configure) { operations.configure_app(raw) } else { operations.install_app(raw) }
        }
        AppCommand::InstallWithEnvironment => {
            // JSON escaping can expand the bounded TOML/env payload; bound the encoded frame too.
            let mut input = Vec::new();
            std::io::stdin().take(8 * 1024 * 1024 + 1).read_to_end(&mut input)?;
            if input.len() > 8 * 1024 * 1024 { return Err(ripuh::RipuhError::Validation("registration request too large".into())); }
            let request: ripuh::app::RegistrationWithEnvironment = serde_json::from_slice(&input).map_err(|_| ripuh::RipuhError::Validation("invalid registration request".into()))?;
            operations.install_app_with_environment(request.config, Some(&request.environment))
        }
        AppCommand::ReadEnvironment { app } => {
            let snapshot = operations.read_environment(&AppName::parse(app)?)?;
            serde_json::to_writer(std::io::stdout().lock(), &snapshot)
                .map_err(|_| ripuh::RipuhError::Message("could not transmit private environment snapshot".into()))
        }
        AppCommand::ReplaceEnvironment { app } => {
            let mut input = Vec::new();
            std::io::stdin().take(8 * 1024 * 1024 + 1).read_to_end(&mut input)?;
            if input.len() > 8 * 1024 * 1024 { return Err(ripuh::RipuhError::Validation("environment edit request too large".into())); }
            let request: ripuh::app::EnvironmentReplacement = serde_json::from_slice(&input)
                .map_err(|_| ripuh::RipuhError::Validation("invalid environment edit request".into()))?;
            operations.replace_environment(&AppName::parse(app)?, &request)
        }
        AppCommand::Remove { app } => operations.remove_app(&AppName::parse(app)?),
    }
}

fn run_deployment<R: ripuh::util::command::CommandRunner>(
    command: DeploymentCommand,
    operations: &PrivilegedOperations<'_, R>,
) -> ripuh::Result<()> {
    match command {
        DeploymentCommand::Deploy {
            app,
            artifact,
            checksum,
        } => {
            let app = AppName::parse(app)?;
            let artifact = ArtifactName::parse_base(&artifact)?;
            operations.deploy_from_reader(&app, &artifact, &checksum, &mut std::io::stdin())
        }
        DeploymentCommand::Rollback { app, release } => {
            let app = AppName::parse(app)?;
            let release = release.map(ReleaseId::parse).transpose()?;
            println!("{}", operations.rollback(&app, release.as_ref())?);
            Ok(())
        }
        DeploymentCommand::SetVersion { app, release, restart_now } => {
            operations.set_version(&AppName::parse(app)?, &ReleaseId::parse(release)?, restart_now)
        }
        DeploymentCommand::ReportVersions { app, list } => operations.report_versions(&AppName::parse(app)?, list),
        DeploymentCommand::Prune { app } => {
            for release in operations.prune(&AppName::parse(app)?)? {
                println!("{release}");
            }
            Ok(())
        }
    }
}

fn run_hook<R: ripuh::util::command::CommandRunner>(
    command: HookCommand,
    operations: &PrivilegedOperations<'_, R>,
) -> ripuh::Result<()> {
    match command {
        HookCommand::Add {
            event,
            app,
            order,
            timeout,
        } => {
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes)?;
            let app = app.map(AppName::parse).transpose()?;
            println!(
                "{}",
                operations.hook_add(event, app, order, timeout, &bytes)?
            );
            Ok(())
        }
        HookCommand::Remove { id } => operations.hook_remove(&HookId::parse(id)?),
        HookCommand::Enable { id } => operations.hook_set_enabled(&HookId::parse(id)?, true),
        HookCommand::Disable { id } => operations.hook_set_enabled(&HookId::parse(id)?, false),
        HookCommand::Test { id } => operations.hook_test(&HookId::parse(id)?),
    }
}

fn run_updater<R: ripuh::util::command::CommandRunner>(
    command: UpdaterCommand,
    operations: &PrivilegedOperations<'_, R>,
) -> ripuh::Result<()> {
    match command {
        UpdaterCommand::Process => {
            let count = operations.process_updater()?;
            println!("processed {count} artifact(s)");
        }
        UpdaterCommand::Status => {
            let status = operations.updater_status()?;
            println!("Ready:       {}", status.ready);
            println!("Payloads:    {}", status.payloads);
            println!("Quarantined: {}", status.quarantined);
        }
    }
    Ok(())
}

fn run_deploy_key<R: ripuh::util::command::CommandRunner>(
    command: DeployKeyCommand,
    operations: &PrivilegedOperations<'_, R>,
) -> ripuh::Result<()> {
    match command {
        DeployKeyCommand::Add { identity } => {
            let identity = DeployIdentityName::parse(identity)?;
            let mut key = Vec::new();
            std::io::stdin().read_to_end(&mut key)?;
            operations.deploy_key_add(&identity, &key)
        }
        DeployKeyCommand::Remove { identity } => {
            operations.deploy_key_remove(&DeployIdentityName::parse(identity)?)
        }
    }
}

fn run_edge<R: ripuh::util::command::CommandRunner>(
    command: EdgeCommand,
    operations: &PrivilegedOperations<'_, R>,
) -> ripuh::Result<()> {
    match command {
        EdgeCommand::Route { command } => match command {
            EdgeRouteCommand::Put { replace } => {
                let mut input = String::new();
                std::io::stdin().read_to_string(&mut input)?;
                let route =
                    operations.edge_put(toml::from_str::<RawEdgeRoute>(&input)?, replace)?;
                println!("{} -> {}", route.host, route.upstream);
                Ok(())
            }
            EdgeRouteCommand::Remove { host } => operations.edge_remove(&EdgeHost::parse(host)?),
        },
        EdgeCommand::Test => operations.edge_test(),
        EdgeCommand::Reload => operations.edge_reload(),
        EdgeCommand::Tls { command } => match command {
            EdgeTlsCommand::Issue { host } => operations.edge_tls_issue(&EdgeHost::parse(host)?),
            EdgeTlsCommand::Renew { dry_run } => operations.edge_tls_renew(dry_run),
        },
    }
}
