//! Workstation CLI for establishing trust with RIPUH hosts and uploading artifacts.
//!
//! Administrative SSH access is used only for bootstrap/authorisation operations and is
//! never persisted in host profiles; routine uploads use the restricted deploy identity.

use clap::{Args, Parser, Subcommand};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfileName, InitOptions, RemoteModules, RipuhDev};
use ripuh::edge::validate_email;
use ripuh::util::command::ProcessCommandRunner;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "ripuhdev",
    about = "RIPUH workstation host and deployment client",
    version = ripuh::VERSION
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Bootstrap an Ubuntu VM and establish this workstation's restricted deploy identity.
    Init(InitArgs),
    /// List configured RIPUH host profiles.
    Hosts,
    /// Manage local host profiles.
    Host {
        #[command(subcommand)]
        command: HostCommand,
    },
    /// Manage local per-host deployment keypairs.
    Identity {
        #[command(subcommand)]
        command: IdentityCommand,
    },
    /// Authorise a local deployment identity using one-time administrator SSH access.
    Authorise(RemoteIdentityArgs),
    /// Revoke a deployment identity using one-time administrator SSH access.
    Unauthorise(RemoteIdentityArgs),
    /// Verify the restricted SFTP deployment connection.
    Test(HostIdentityArgs),
    /// Upload artifact and checksum before publishing the ready marker.
    Upload(UploadArgs),
}

#[derive(Args, Debug)]
struct InitArgs {
    profile: String,
    #[arg(long)]
    host: String,
    #[arg(long, default_value_t = 22)]
    port: u16,
    #[arg(long)]
    identity: String,
    #[command(flatten)]
    admin: AdminArgs,
    #[arg(long)]
    server_package: Option<PathBuf>,
    #[arg(long)]
    skip_system_upgrade: bool,
    /// Install RIPUH's optional edge module.
    #[arg(long = "edge", alias = "nginx")]
    nginx: bool,
    /// Install RIPUH automatic TLS management. Implies --edge.
    #[arg(long)]
    auto_tls: bool,
    /// ACME account email used by Certbot.
    #[arg(long, alias = "email")]
    tls_email: Option<String>,
    /// Never prompt for optional modules; unspecified options default to off.
    #[arg(long)]
    non_interactive: bool,
}

#[derive(Args, Debug, Clone, Default)]
struct AdminArgs {
    /// Existing privileged SSH username. Not persisted.
    #[arg(long)]
    admin_user: Option<String>,
    /// Existing privileged SSH private key. Not persisted.
    #[arg(long)]
    admin_identity: Option<PathBuf>,
    /// SSH config alias to use instead of --admin-user. Not persisted.
    #[arg(long)]
    admin_ssh_host: Option<String>,
    /// Override the administrator SSH port only.
    #[arg(long)]
    admin_port: Option<u16>,
}

impl AdminArgs {
    fn access(self) -> AdminAccess {
        AdminAccess {
            ssh_host: self.admin_ssh_host,
            user: self.admin_user,
            identity: self.admin_identity,
            port: self.admin_port,
        }
    }
}

#[derive(Subcommand, Debug)]
enum HostCommand {
    Add {
        profile: String,
        #[arg(long)]
        host: String,
        #[arg(long, default_value_t = 22)]
        port: u16,
        #[arg(long)]
        identity: String,
    },
    Show {
        profile: String,
    },
    /// Detect and cache the remote host platform using one-time administrator SSH access.
    Probe {
        profile: String,
        #[command(flatten)]
        admin: AdminArgs,
    },
    Remove {
        profile: String,
        #[arg(long)]
        purge_keys: bool,
    },
}

#[derive(Subcommand, Debug)]
enum IdentityCommand {
    List {
        profile: String,
    },
    Create {
        profile: String,
        #[arg(long)]
        identity: Option<String>,
    },
    Remove {
        profile: String,
        #[arg(long)]
        identity: Option<String>,
    },
}

#[derive(Args, Debug)]
struct RemoteIdentityArgs {
    profile: String,
    #[arg(long)]
    identity: Option<String>,
    #[command(flatten)]
    admin: AdminArgs,
}

#[derive(Args, Debug)]
struct HostIdentityArgs {
    profile: String,
    #[arg(long)]
    identity: Option<String>,
}

#[derive(Args, Debug)]
struct UploadArgs {
    profile: String,
    artifact: PathBuf,
    #[arg(long)]
    identity: Option<String>,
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
    let dev = RipuhDev::new(&runner, DevPaths::production()?);

    match cli.command {
        Command::Init(args) => {
            let profile = HostProfileName::parse(args.profile)?;
            let identity = DeployIdentityName::parse(args.identity)?;
            let modules = resolve_modules(
                args.nginx,
                args.auto_tls,
                args.tls_email,
                args.non_interactive,
            )?;
            println!("initialising {profile} for deployment identity {identity}");
            if modules.nginx {
                println!("optional module: edge");
            }
            if modules.auto_tls {
                println!("optional module: auto-tls");
            }
            dev.init(
                &profile,
                args.host,
                args.port,
                &identity,
                &args.admin.access(),
                InitOptions {
                    server_package: args.server_package.as_deref(),
                    skip_system_upgrade: args.skip_system_upgrade,
                    modules,
                },
            )?;
            println!("{profile}: RIPUH host ready");
        }
        Command::Hosts => {
            let hosts = dev.hosts()?;
            if hosts.is_empty() {
                println!("no RIPUH host profiles configured");
            }
            for host in hosts {
                println!(
                    "{:<24} {:<32} identity={}",
                    host.name,
                    format!("{}:{}", host.host, host.port),
                    host.default_identity
                );
            }
        }
        Command::Host { command } => run_host_command(&dev, command)?,
        Command::Identity { command } => run_identity_command(&dev, command)?,
        Command::Authorise(args) => {
            let host = HostProfileName::parse(args.profile)?;
            let identity = parse_optional_identity(args.identity)?;
            dev.authorise(&host, identity.as_ref(), &args.admin.access())?;
            println!("{host}: deployment identity authorised");
        }
        Command::Unauthorise(args) => {
            let host = HostProfileName::parse(args.profile)?;
            let identity = parse_optional_identity(args.identity)?;
            dev.unauthorise(&host, identity.as_ref(), &args.admin.access())?;
            println!("{host}: deployment identity revoked remotely; local key retained");
        }
        Command::Test(args) => {
            let host = HostProfileName::parse(args.profile)?;
            let identity = parse_optional_identity(args.identity)?;
            dev.test(&host, identity.as_ref())?;
            println!("{host}: restricted deployment connection OK");
        }
        Command::Upload(args) => {
            let host = HostProfileName::parse(args.profile)?;
            let identity = parse_optional_identity(args.identity)?;
            let artifact = dev.upload(&host, &args.artifact, identity.as_ref())?;
            println!(
                "{host}: uploaded {} and activated {}.ready",
                args.artifact.display(),
                artifact.base()
            );
        }
    }
    Ok(())
}

fn run_host_command<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>,
    command: HostCommand,
) -> ripuh::Result<()> {
    match command {
        HostCommand::Add {
            profile,
            host,
            port,
            identity,
        } => {
            let name = HostProfileName::parse(profile)?;
            let identity = DeployIdentityName::parse(identity)?;
            let profile = dev.add_host(&name, host, port, &identity)?;
            println!("added {} -> {}:{}", profile.name, profile.host, profile.port);
        }
        HostCommand::Show { profile } => {
            let profile = dev.host(&HostProfileName::parse(profile)?)?;
            println!("Profile:          {}", profile.name);
            println!("Host:             {}:{}", profile.host, profile.port);
            println!("Deploy user:      {}", profile.deploy_user);
            println!("Default identity: {}", profile.default_identity);
            println!(
                "Platform:         {}",
                profile
                    .platform
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "unknown".to_owned())
            );
        }
        HostCommand::Probe { profile, admin } => {
            let name = HostProfileName::parse(profile)?;
            let platform = dev.probe_platform(&name, &admin.access())?;
            println!("{name}: {platform}");
        }
        HostCommand::Remove {
            profile,
            purge_keys,
        } => {
            let name = HostProfileName::parse(profile)?;
            dev.remove_host(&name, purge_keys)?;
            println!(
                "removed host profile {name}{}",
                if purge_keys { " and local keys" } else { "" }
            );
        }
    }
    Ok(())
}

fn run_identity_command<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>,
    command: IdentityCommand,
) -> ripuh::Result<()> {
    match command {
        IdentityCommand::List { profile } => {
            let host = HostProfileName::parse(profile)?;
            let identities = dev.list_identities(&host)?;
            if identities.is_empty() {
                println!("no local identities for {host}");
            }
            for identity in identities {
                println!("{identity}");
            }
        }
        IdentityCommand::Create { profile, identity } => {
            let host = HostProfileName::parse(profile)?;
            let profile = dev.host(&host)?;
            let identity = parse_optional_identity(identity)?
                .unwrap_or(profile.default_identity()?);
            let path = dev.create_identity(&host, &identity)?;
            println!("created {identity} at {}", path.display());
        }
        IdentityCommand::Remove { profile, identity } => {
            let host = HostProfileName::parse(profile)?;
            let profile = dev.host(&host)?;
            let identity = parse_optional_identity(identity)?
                .unwrap_or(profile.default_identity()?);
            dev.remove_identity(&host, &identity)?;
            println!(
                "removed local identity {identity}; remote authorisation is unchanged"
            );
        }
    }
    Ok(())
}

fn parse_optional_identity(
    identity: Option<String>,
) -> ripuh::Result<Option<DeployIdentityName>> {
    identity.map(DeployIdentityName::parse).transpose()
}

fn resolve_modules(
    mut nginx: bool,
    mut auto_tls: bool,
    mut email: Option<String>,
    non_interactive: bool,
) -> ripuh::Result<RemoteModules> {
    if auto_tls {
        nginx = true;
    }

    let interactive =
        io::stdin().is_terminal() && io::stdout().is_terminal() && !non_interactive;
    if interactive && !nginx && !auto_tls {
        nginx = prompt_yes_no("Install RIPUH-managed edge routing?", false)?;
    }
    if interactive && nginx && !auto_tls {
        auto_tls = prompt_yes_no("Install RIPUH automatic TLS management (Certbot)?", false)?;
    }

    if auto_tls {
        nginx = true;
        if email.is_none() && interactive {
            email = Some(prompt_line("ACME account email")?);
        }
        let value = email.as_deref().ok_or_else(|| {
            ripuh::RipuhError::Validation(
                "--auto-tls requires --tls-email in non-interactive mode".to_owned(),
            )
        })?;
        validate_email(value)?;
    }

    Ok(RemoteModules {
        nginx,
        auto_tls,
        tls_email: email,
    })
}

fn prompt_yes_no(label: &str, default: bool) -> ripuh::Result<bool> {
    let suffix = if default { "[Y/n]" } else { "[y/N]" };
    print!("{label} {suffix} ");
    io::stdout().flush()?;

    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let value = line.trim().to_ascii_lowercase();
    if value.is_empty() {
        return Ok(default);
    }
    match value.as_str() {
        "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        _ => Err(ripuh::RipuhError::Validation(
            "expected yes or no".to_owned(),
        )),
    }
}

fn prompt_line(label: &str) -> ripuh::Result<String> {
    print!("{label}: ");
    io::stdout().flush()?;

    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let value = line.trim().to_owned();
    if value.is_empty() {
        Err(ripuh::RipuhError::Validation(format!(
            "{label} cannot be empty"
        )))
    } else {
        Ok(value)
    }
}
