use clap::{Parser, Subcommand};
use ripuh::app::{AppName, RawAppConfig};
use ripuh::deployment::{ArtifactName, ReleaseId};
use ripuh::privilege::{ensure_running_as_root, PrivilegedOperations};
use ripuh::util::command::ProcessCommandRunner;
use std::io::Read;

#[derive(Parser, Debug)]
#[command(name = "ripuh-priv", about = "RIPUH constrained privileged helper", version = ripuh::VERSION)]
struct Cli { #[command(subcommand)] command: Command }

#[derive(Subcommand, Debug)]
enum Command {
    Service { #[command(subcommand)] command: ServiceCommand },
    App { #[command(subcommand)] command: AppCommand },
    Deployment { #[command(subcommand)] command: DeploymentCommand },
    Updater { #[command(subcommand)] command: UpdaterCommand },
    Hook { #[command(subcommand)] command: HookCommand },
    Install { #[command(flatten)] args: InstallArgs },
}

#[derive(Subcommand, Debug)]
enum ServiceCommand {
    Start { app: String }, Stop { app: String }, Restart { app: String }, Enable { app: String }, Disable { app: String },
}

#[derive(Subcommand, Debug)]
enum AppCommand { Install, Remove { app: String } }

#[derive(Subcommand, Debug)]
enum DeploymentCommand {
    /// Read the archive from stdin. `artifact` is the validated basename without `.tar.gz`.
    Deploy { app: String, artifact: String, checksum: String },
    Rollback { app: String, release: Option<String> },
    Prune { app: String },
}

// Filled in by later milestones; declaring semantic namespaces now keeps the sudo surface stable.
#[derive(Subcommand, Debug)]
enum UpdaterCommand { Process }
#[derive(Subcommand, Debug)]
enum HookCommand { Placeholder }

#[derive(clap::Args, Debug)]
struct InstallArgs {
    #[arg(long)] deploy_authorized_key: Option<std::path::PathBuf>,
    #[arg(long)] skip_system_upgrade: bool,
    #[arg(long)] non_interactive: bool,
}

fn main() {
    tracing_subscriber::fmt().with_target(false).with_max_level(tracing::Level::WARN).init();
    if let Err(error) = run() { eprintln!("error: {error}"); std::process::exit(1); }
}

fn run() -> ripuh::Result<()> {
    let cli = Cli::parse();
    let runner = ProcessCommandRunner;
    ensure_running_as_root(&runner)?;
    let operations = PrivilegedOperations::production(&runner);

    match cli.command {
        Command::Service { command } => {
            let (action, app) = match command {
                ServiceCommand::Start { app } => ("start", app), ServiceCommand::Stop { app } => ("stop", app),
                ServiceCommand::Restart { app } => ("restart", app), ServiceCommand::Enable { app } => ("enable", app),
                ServiceCommand::Disable { app } => ("disable", app),
            };
            operations.service_action(&AppName::parse(app)?, action)
        }
        Command::App { command } => match command {
            AppCommand::Install => {
                let mut input = String::new(); std::io::stdin().read_to_string(&mut input)?;
                let raw: RawAppConfig = toml::from_str(&input)?; operations.install_app(raw)
            }
            AppCommand::Remove { app } => operations.remove_app(&AppName::parse(app)?),
        },
        Command::Deployment { command } => match command {
            DeploymentCommand::Deploy { app, artifact, checksum } => {
                let app = AppName::parse(app)?; let artifact = ArtifactName::parse_base(&artifact)?;
                operations.deploy_from_reader(&app, &artifact, &checksum, &mut std::io::stdin())
            }
            DeploymentCommand::Rollback { app, release } => {
                let app = AppName::parse(app)?; let release = release.map(ReleaseId::parse).transpose()?;
                let selected = operations.rollback(&app, release.as_ref())?; println!("{selected}"); Ok(())
            }
            DeploymentCommand::Prune { app } => {
                let removed = operations.prune(&AppName::parse(app)?)?;
                for release in removed { println!("{release}"); }
                Ok(())
            }
        },
        Command::Updater { command: UpdaterCommand::Process } => Err(ripuh::RipuhError::Message("updater processing is introduced in milestone 5".to_owned())),
        Command::Hook { command: HookCommand::Placeholder } => Err(ripuh::RipuhError::Message("hook management is introduced in milestone 4".to_owned())),
        Command::Install { .. } => Err(ripuh::RipuhError::Message("host installation is introduced in milestone 6".to_owned())),
    }
}
