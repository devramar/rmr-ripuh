use clap::{Parser, Subcommand};
use ripuh::app::{AppName, RawAppConfig};
use ripuh::privilege::{ensure_running_as_root, PrivilegedOperations};
use ripuh::util::command::ProcessCommandRunner;
use std::io::Read;

#[derive(Parser, Debug)]
#[command(name = "ripuh-priv", about = "RIPUH constrained privileged helper", version = ripuh::VERSION)]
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
    /// Read a complete application TOML definition from stdin and install it.
    Install,
    Remove { app: String },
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
    // Production paths only. No environment-derived root/config override is accepted here.
    let operations = PrivilegedOperations::production(&runner);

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
        Command::App { command } => match command {
            AppCommand::Install => {
                let mut input = String::new();
                std::io::stdin().read_to_string(&mut input)?;
                let raw: RawAppConfig = toml::from_str(&input)?;
                operations.install_app(raw)
            }
            AppCommand::Remove { app } => operations.remove_app(&AppName::parse(app)?),
        },
    }
}
