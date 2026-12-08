//! Hierarchical workstation CLI. All remote operations delegate to the dev layer.
//! W4.2a establishes the interface; later milestones implement pending operations.

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use ripuh::app::AppName;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::deployment::{ArtifactName, ReleaseId, artifact::inspect_artifact, sha256_file};
use ripuh::dev::{
    AdminAccess, DevPaths, HostProfileName, InitOptions, RemoteModules, RipuhDev,
    create_admin_keypair, default_ssh_directory,
};
use ripuh::edge::validate_email;
use ripuh::util::command::ProcessCommandRunner;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

const ROOT_GUIDANCE: &str = "Server scope: ripuhdev <server> <command>
Application scope: ripuhdev <server> <app> <command>

Append --help at any command level for context-specific guidance.\nFor a guide on quickstarting RIPUH, run `ripuhdev --quickstart`.\n\nW4.2 is in development. Commands marked pending are not yet available.\nThe former flat CLI has been replaced.";
const ROOT_RESERVED: &[&str] = &["util", "servers", "help"];
const SERVER_RESERVED: &[&str] = &[
    "status",
    "doctor",
    "credentials",
    "identity",
    "service",
    "help",
];

#[derive(Parser, Debug)]
#[command(name = "ripuhdev", version = ripuh::VERSION, about = "RIPUH workstation management client", after_help = ROOT_GUIDANCE, arg_required_else_help = true, args_conflicts_with_subcommands = true, disable_help_subcommand = true)]
struct Cli {
    /// View the offline new-machine setup guide.
    #[arg(long)]
    quickstart: bool,
    #[command(subcommand)]
    command: Option<RootCommand>,
}

#[derive(Subcommand, Debug)]
enum RootCommand {
    /// Workstation utilities and server bootstrap.
    Util {
        #[command(subcommand)]
        command: UtilCommand,
    },
    /// Manage local server profiles (not remote installations).
    Servers {
        #[command(subcommand)]
        command: ServersCommand,
    },
    /// Manage a named server. Example: ripuhdev my-server --help
    #[command(external_subcommand)]
    Server(Vec<OsString>),
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "W4.2a parses arguments for explicitly pending operations"
)]
enum UtilCommand {
    /// Bootstrap with explicit flags; interactive password-first wizard pending W4.2c.
    Bootstrap(BootstrapArgs),
    /// Generate an administrator Ed25519 SSH keypair.
    CreateCredentials {
        /// Optional credential name; omit for interactive input.
        name: Option<String>,
        /// Directory in which to create the keypair.
        #[arg(long)]
        directory: Option<PathBuf>,
        /// Generate without a passphrase (explicit opt-in).
        #[arg(long)]
        no_passphrase: bool,
        /// Do not prompt; requires a name and --no-passphrase.
        #[arg(long)]
        non_interactive: bool,
    },
}

#[derive(Args, Debug)]
struct BootstrapArgs {
    /// Local server profile. Omit for the planned interactive wizard.
    profile: Option<String>,
    #[arg(long, requires = "profile")]
    host: Option<String>,
    #[arg(long, default_value_t = 22)]
    port: u16,
    #[arg(long, requires = "profile")]
    identity: Option<String>,
    #[command(flatten)]
    admin: AdminArgs,
    /// Local server distribution; remote release download is not implemented.
    #[arg(long)]
    server_package: Option<PathBuf>,
    #[arg(long)]
    skip_system_upgrade: bool,
    /// Install RIPUH's optional edge module.
    #[arg(long = "edge", alias = "nginx")]
    nginx: bool,
    /// Install automatic TLS management. Implies --edge.
    #[arg(long)]
    auto_tls: bool,
    /// ACME account email used by Certbot.
    #[arg(long, alias = "email")]
    tls_email: Option<String>,
    /// Disable optional module prompts; unspecified options default to off.
    #[arg(long)]
    non_interactive: bool,
}

#[derive(Args, Debug, Clone, Default)]
struct AdminArgs {
    /// Override the stored administrator SSH username.
    #[arg(long, conflicts_with = "admin_ssh_host")]
    admin_user: Option<String>,
    /// Existing privileged SSH private key path.
    #[arg(long)]
    admin_identity: Option<PathBuf>,
    /// SSH config alias instead of --admin-user.
    #[arg(long)]
    admin_ssh_host: Option<String>,
    /// Override only the administrator SSH port.
    #[arg(long)]
    admin_port: Option<u16>,
    /// Ignore stored admin references for this invocation.
    #[arg(long)]
    no_stored_credentials: bool,
}

impl AdminArgs {
    fn access(self) -> AdminAccess {
        AdminAccess {
            ssh_host: self.admin_ssh_host,
            user: self.admin_user,
            identity: self.admin_identity,
            port: self.admin_port,
            no_stored_credentials: self.no_stored_credentials,
        }
    }
}

#[derive(Subcommand, Debug)]
enum ServersCommand {
    /// List locally configured profiles.
    List,
    /// Register a local profile without installing anything remotely.
    Add {
        profile: String,
        #[arg(long)]
        host: String,
        #[arg(long, default_value_t = 22)]
        port: u16,
        #[arg(long)]
        identity: String,
    },
    /// Remove a local profile. Remote authorisation is unchanged.
    Remove {
        profile: String,
        /// Also remove the local deployment key directory.
        #[arg(long)]
        purge_keys: bool,
    },
}

#[derive(Parser, Debug)]
#[command(
    about = "Manage a RIPUH server",
    after_help = "Application commands: ripuhdev <server> <app> --help\nAdministrative operations use stored credentials or explicit overrides.",
    disable_help_subcommand = true
)]
struct ServerCli {
    #[command(subcommand)]
    command: ServerCommand,
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "W4.2a parses arguments for explicitly pending operations"
)]
enum ServerCommand {
    /// Show local profile information; optionally detect the remote platform.
    Status {
        /// Probe and cache the platform over administrator SSH.
        #[arg(long)]
        probe: bool,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Run remote host diagnostics (pending W4.2d).
    Doctor(AdminArgs),
    /// Manage local admin credential references.
    Credentials {
        #[command(subcommand)]
        command: CredentialsCommand,
    },
    /// Manage restricted deployment identities.
    Identity {
        #[command(subcommand)]
        command: IdentityCommand,
    },
    /// Manage registered remote applications (pending W4.2e).
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    /// Manage a named application. Example: ripuhdev my-server my-api --help
    #[command(external_subcommand)]
    App(Vec<OsString>),
}

#[derive(Subcommand, Debug)]
enum CredentialsCommand {
    /// Store a username and private-key path, not key contents.
    Store { user: String, path: PathBuf },
    /// Display stored references.
    Show,
    /// Remove references without deleting the referenced key.
    Forget,
}

#[derive(Args, Debug)]
struct IdentityArgs {
    /// Override the profile's default deployment identity.
    #[arg(long)]
    identity: Option<String>,
}

#[derive(Args, Debug)]
struct RemoteIdentityArgs {
    #[command(flatten)]
    identity: IdentityArgs,
    #[command(flatten)]
    admin: AdminArgs,
}

#[derive(Subcommand, Debug)]
enum IdentityCommand {
    /// List local deployment identities.
    List,
    /// Create a local restricted deployment keypair.
    Create(IdentityArgs),
    /// Delete the local keypair; does not revoke remote access.
    Remove(IdentityArgs),
    /// Authorise a local public key on the server using admin SSH.
    Authorise(RemoteIdentityArgs),
    /// Revoke the remote authorisation; retain the local keypair.
    Unauthorise(RemoteIdentityArgs),
    /// Test the restricted SFTP connection.
    Test(IdentityArgs),
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "W4.2a parses arguments for explicitly pending operations"
)]
enum ServiceCommand {
    /// List registered applications.
    List(AdminArgs),
    /// Register from an existing TOML configuration.
    Add {
        app: String,
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        non_interactive: bool,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Create a service with an editor and confirmation.
    Create {
        app: String,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Remove a registered service.
    Remove {
        app: String,
        #[command(flatten)]
        admin: AdminArgs,
    },
}

#[derive(Parser, Debug)]
#[command(
    about = "Manage a RIPUH application",
    after_help = "Uploads use restricted deploy credentials. Other application operations are pending W4.2d/e/g.",
    disable_help_subcommand = true
)]
struct AppCli {
    #[command(subcommand)]
    command: AppCommand,
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "W4.2a parses arguments for explicitly pending operations"
)]
enum AppCommand {
    /// Report native service state (pending W4.2e).
    Status(AdminArgs),
    /// Start the application (pending W4.2e).
    Start(AdminArgs),
    /// Stop the application (pending W4.2e).
    Stop(AdminArgs),
    /// Restart the application (pending W4.2e).
    Restart(AdminArgs),
    /// Enable startup at boot (pending W4.2e).
    Enable(AdminArgs),
    /// Disable startup at boot (pending W4.2e).
    Disable(AdminArgs),
    /// Upload a canonical artifact; plain tar and stdin pending W4.2f.
    Upload(UploadArgs),
    /// Read or follow application logs (pending W4.2e).
    Logs {
        #[arg(short, long)]
        follow: bool,
        #[arg(long)]
        lines: Option<u32>,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Validate application configuration (pending W4.2e).
    Validate(AdminArgs),
    /// Display or edit application configuration (pending W4.2e).
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Inspect and select immutable releases (pending W4.2g).
    Version {
        #[command(subcommand)]
        command: VersionCommand,
    },
}

#[derive(Args, Debug)]
struct UploadArgs {
    /// Canonical .tar.gz file; ordinary tar.gz or '-' stdin pending W4.2f.
    artifact: PathBuf,
    /// Explicit release ID; automatic preparation pending W4.2f.
    #[arg(long)]
    version: Option<String>,
    /// Git commit metadata.
    #[arg(long)]
    git_commit: Option<String>,
    /// Target runtime; automatic inference pending W4.2f.
    #[arg(long)]
    runtime: Option<String>,
    /// Informational build label (defaults to Release for generated manifests in W4.2f).
    #[arg(long)]
    configuration: Option<String>,
    #[command(flatten)]
    identity: IdentityArgs,
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "W4.2a parses arguments for explicitly pending operations"
)]
enum ConfigCommand {
    /// Show trusted server-side configuration.
    Show(AdminArgs),
    /// Edit through a local editor and confirm the change.
    Edit(AdminArgs),
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "W4.2a parses arguments for explicitly pending operations"
)]
enum VersionCommand {
    /// List retained releases (execution history pending W4.2h).
    List(AdminArgs),
    /// Show selected and running releases.
    Current(AdminArgs),
    /// Select a retained release; optionally restart immediately.
    Set {
        version: String,
        #[arg(long)]
        restart_now: bool,
        #[command(flatten)]
        admin: AdminArgs,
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

fn pending<T>(feature: &str, milestone: &str) -> ripuh::Result<T> {
    Err(ripuh::RipuhError::Message(format!(
        "{feature} is not yet implemented (pending {milestone})"
    )))
}

fn reject_reserved(name: &str, reserved: &[&str], scope: &str) -> ripuh::Result<()> {
    if reserved.iter().any(|word| name.eq_ignore_ascii_case(word)) {
        return Err(ripuh::RipuhError::Validation(format!(
            "'{name}' is a reserved {scope} command name; choose a different name"
        )));
    }
    Ok(())
}

fn server_name(value: String) -> ripuh::Result<HostProfileName> {
    reject_reserved(&value, ROOT_RESERVED, "workstation")?;
    HostProfileName::parse(value)
}

fn app_name(value: String) -> ripuh::Result<AppName> {
    reject_reserved(&value, SERVER_RESERVED, "server")?;
    AppName::parse(value)
}

/// External subcommands retain native OsStrings for paths. Parse the dynamic scope
/// using another typed clap command; help never needs a profile or a network call.
fn dynamic_scope<T: CommandFactory + FromArgMatches>(
    args: Vec<OsString>,
    parent: &str,
    validate: impl FnOnce(String) -> ripuh::Result<String>,
) -> ripuh::Result<(String, T)> {
    let mut args = args.into_iter();
    let name = args
        .next()
        .and_then(|value| value.into_string().ok())
        .ok_or_else(|| ripuh::RipuhError::Validation("scope name must be UTF-8".to_owned()))?;
    let name = validate(name)?;
    let bin = format!("{parent} {name}");
    let matches = T::command()
        .bin_name(bin.clone())
        .get_matches_from(std::iter::once(OsString::from(bin)).chain(args));
    let command = T::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    Ok((name, command))
}

fn run() -> ripuh::Result<()> {
    let cli = Cli::parse();
    if cli.quickstart {
        return show_quickstart();
    }
    let Some(command) = cli.command else {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    };
    // Finish parsing dynamic scopes before resolving local configuration paths.
    // This includes help on unregistered servers and machines without HOME/APPDATA.
    match command {
        RootCommand::Server(args) => {
            let (name, cli) = dynamic_scope::<ServerCli>(args, "ripuhdev", |name| {
                server_name(name).map(|name| name.to_string())
            })?;
            let host = server_name(name)?;
            match cli.command {
                ServerCommand::App(args) => {
                    let (name, cli) =
                        dynamic_scope::<AppCli>(args, &format!("ripuhdev {host}"), |name| {
                            app_name(name).map(|name| name.to_string())
                        })?;
                    let app = app_name(name)?;
                    run_app(&host, &app, cli.command)
                }
                command => with_dev(|dev| run_server(dev, &host, command)),
            }
        }
        RootCommand::Util { command } => match command {
            UtilCommand::Bootstrap(args) if args.profile.is_none() => pending(
                "interactive bootstrap",
                "W4.2c; use util bootstrap <profile> with explicit flags for now",
            ),
            UtilCommand::Bootstrap(args) => with_dev(|dev| run_bootstrap(dev, args)),
            UtilCommand::CreateCredentials {
                name,
                directory,
                no_passphrase,
                non_interactive,
            } => run_create_credentials(name, directory, no_passphrase, non_interactive),
        },
        RootCommand::Servers { command } => with_dev(|dev| run_servers(dev, command)),
    }
}

fn show_quickstart() -> ripuh::Result<()> {
    use std::process::{Command, Stdio};
    const GUIDE: &str = include_str!("../../docs/workstation-setup.txt");
    // Don't page redirected or piped output; scripts and offline tests get plain text.
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let pagers: &[&str] = if cfg!(windows) {
            &["less", "more.com"]
        } else {
            &["less", "more"]
        };
        for pager in pagers {
            let mut command = Command::new(pager);
            if *pager == "less" {
                command.arg("-R");
            }
            let mut child = match command.stdin(Stdio::piped()).spawn() {
                Ok(child) => child,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            let write = child
                .stdin
                .take()
                .ok_or_else(|| ripuh::RipuhError::Message("pager stdin unavailable".to_owned()))?
                .write_all(GUIDE.as_bytes());
            let status = child.wait()?;
            // Quitting early is normal, including a closed pager pipe.
            write.or_else(|error| {
                if error.kind() == io::ErrorKind::BrokenPipe {
                    Ok(())
                } else {
                    Err(error)
                }
            })?;
            if !status.success() {
                return Err(ripuh::RipuhError::Message(format!(
                    "pager exited with {status}"
                )));
            }
            return Ok(());
        }
    }
    io::stdout().write_all(GUIDE.as_bytes())?;
    Ok(())
}

fn run_create_credentials(
    name: Option<String>,
    directory: Option<PathBuf>,
    no_passphrase: bool,
    non_interactive: bool,
) -> ripuh::Result<()> {
    let interactive = !non_interactive && io::stdin().is_terminal() && io::stdout().is_terminal();
    if !interactive && (!no_passphrase || name.is_none()) {
        return Err(ripuh::RipuhError::Validation(
            "non-interactive key generation requires a name and --no-passphrase".to_owned(),
        ));
    }
    let name = match name {
        Some(name) => name,
        None => prompt_line("Credential name")?,
    };
    let directory = match directory {
        Some(directory) => directory,
        None => {
            let default = default_ssh_directory()?;
            if interactive {
                print!("Storage directory [{}]: ", default.display());
                io::stdout().flush()?;
                let mut line = String::new();
                if io::stdin().read_line(&mut line)? == 0 {
                    return Err(ripuh::RipuhError::Message(
                        "key generation cancelled".to_owned(),
                    ));
                }
                if line.trim().is_empty() {
                    default
                } else {
                    PathBuf::from(line.trim())
                }
            } else {
                default
            }
        }
    };
    let no_passphrase = no_passphrase
        || (interactive && !prompt_yes_no("Protect private key with a passphrase?", true)?);
    let (private, public) =
        create_admin_keypair(&ProcessCommandRunner, &name, &directory, no_passphrase)?;
    println!("Private key: {}", private.display());
    println!("Public key:  {}", public.display());
    println!("Authorise only the public key on the server. Keep the private key local.");
    Ok(())
}

fn with_dev<T>(
    operation: impl FnOnce(&RipuhDev<'_, ProcessCommandRunner>) -> ripuh::Result<T>,
) -> ripuh::Result<T> {
    let runner = ProcessCommandRunner;
    let dev = RipuhDev::new(&runner, DevPaths::production()?);
    operation(&dev)
}

fn run_bootstrap<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>,
    args: BootstrapArgs,
) -> ripuh::Result<()> {
    let required = |value: Option<String>, flag: &str| {
        value.ok_or_else(|| {
            ripuh::RipuhError::Validation(format!("explicit bootstrap requires {flag}"))
        })
    };
    let profile = server_name(required(args.profile, "a profile name")?)?;
    let host = required(args.host, "--host")?;
    let identity = DeployIdentityName::parse(required(args.identity, "--identity")?)?;
    let modules = resolve_modules(
        args.nginx,
        args.auto_tls,
        args.tls_email,
        args.non_interactive,
    )?;
    println!("initialising {profile} for deployment identity {identity}");
    dev.init(
        &profile,
        host,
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
    Ok(())
}

fn run_servers<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>,
    command: ServersCommand,
) -> ripuh::Result<()> {
    match command {
        ServersCommand::List => {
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
        ServersCommand::Add {
            profile,
            host,
            port,
            identity,
        } => {
            let name = server_name(profile)?;
            let identity = DeployIdentityName::parse(identity)?;
            let profile = dev.add_host(&name, host, port, &identity)?;
            println!(
                "added {} -> {}:{}",
                profile.name, profile.host, profile.port
            );
        }
        ServersCommand::Remove {
            profile,
            purge_keys,
        } => {
            // Allow removal of legacy profiles whose names now collide with namespaces.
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

fn run_server<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>,
    host: &HostProfileName,
    command: ServerCommand,
) -> ripuh::Result<()> {
    match command {
        ServerCommand::Status { probe, admin } => {
            if probe {
                dev.probe_platform(host, &admin.access())?;
            } else if admin.admin_user.is_some()
                || admin.admin_identity.is_some()
                || admin.admin_ssh_host.is_some()
                || admin.admin_port.is_some()
                || admin.no_stored_credentials
            {
                return Err(ripuh::RipuhError::Validation(
                    "server status administrative flags require --probe".to_owned(),
                ));
            }
            let profile = dev.host(host)?;
            println!("Profile:          {}", profile.name);
            println!("Host:             {}:{}", profile.host, profile.port);
            println!("Deploy user:      {}", profile.deploy_user);
            println!("Default identity: {}", profile.default_identity);
            println!(
                "Platform:         {}",
                profile
                    .platform
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "unknown".to_owned())
            );
        }
        ServerCommand::Identity { command } => run_identity(dev, host, command)?,
        ServerCommand::Credentials { command } => match command {
            CredentialsCommand::Store { user, path } => {
                dev.store_credentials(host, user, &path)?;
                println!("{host}: administrator credential references stored");
            }
            CredentialsCommand::Show => {
                if let Some(admin) = dev.host(host)?.credentials.admin {
                    println!("Administrator: {}", admin.user);
                    println!("Identity:      {}", admin.identity.display());
                } else {
                    println!("{host}: no stored administrator credentials");
                }
            }
            CredentialsCommand::Forget => {
                dev.forget_credentials(host)?;
                println!(
                    "{host}: administrator credential references forgotten; SSH keys and remote access unchanged"
                );
            }
        },
        ServerCommand::Doctor(_) => return pending("remote host doctor", "W4.2d"),
        ServerCommand::Service { command } => {
            match command {
                ServiceCommand::Add { app, .. }
                | ServiceCommand::Create { app, .. }
                | ServiceCommand::Remove { app, .. } => {
                    app_name(app)?;
                }
                ServiceCommand::List(_) => {}
            }
            return pending("remote service management", "W4.2e");
        }
        ServerCommand::App(_) => unreachable!("application scope parsed before server dispatch"),
    }
    Ok(())
}

fn run_identity<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>,
    host: &HostProfileName,
    command: IdentityCommand,
) -> ripuh::Result<()> {
    match command {
        IdentityCommand::List => {
            let identities = dev.list_identities(host)?;
            if identities.is_empty() {
                println!("no local identities for {host}");
            }
            for identity in identities {
                println!("{identity}");
            }
        }
        IdentityCommand::Create(args) => {
            let profile = dev.host(host)?;
            let identity =
                parse_optional_identity(args.identity)?.unwrap_or(profile.default_identity()?);
            let path = dev.create_identity(host, &identity)?;
            println!("created {identity} at {}", path.display());
        }
        IdentityCommand::Remove(args) => {
            let profile = dev.host(host)?;
            let identity =
                parse_optional_identity(args.identity)?.unwrap_or(profile.default_identity()?);
            dev.remove_identity(host, &identity)?;
            println!("removed local identity {identity}; remote authorisation is unchanged");
        }
        IdentityCommand::Authorise(args) => {
            let identity = parse_optional_identity(args.identity.identity)?;
            dev.authorise(host, identity.as_ref(), &args.admin.access())?;
            println!("{host}: deployment identity authorised");
        }
        IdentityCommand::Unauthorise(args) => {
            let identity = parse_optional_identity(args.identity.identity)?;
            dev.unauthorise(host, identity.as_ref(), &args.admin.access())?;
            println!("{host}: deployment identity revoked remotely; local key retained");
        }
        IdentityCommand::Test(args) => {
            let identity = parse_optional_identity(args.identity)?;
            dev.test(host, identity.as_ref())?;
            println!("{host}: restricted deployment connection OK");
        }
    }
    Ok(())
}

fn run_app(host: &HostProfileName, app: &AppName, command: AppCommand) -> ripuh::Result<()> {
    match command {
        AppCommand::Upload(args) => {
            if args.artifact.as_os_str() == "-" {
                return pending("stdin artifact preparation", "W4.2f");
            }
            let name = ArtifactName::from_archive_path(&args.artifact).map_err(|_| {
                ripuh::RipuhError::Validation("W4.2a requires a canonical <app>_<version>_<runtime>.tar.gz artifact; ordinary archive preparation is pending W4.2f".to_owned())
            })?;
            if &name.app != app {
                return Err(ripuh::RipuhError::Validation(format!(
                    "artifact application mismatch: target {app}, artifact {}",
                    name.app
                )));
            }
            // Resolve aliases before transport, which uses the canonical filename.
            // A symlink cannot silently change the application/release being uploaded.
            let path = args
                .artifact
                .canonicalize()
                .map_err(|error| ripuh::error::io_error(&args.artifact, error))?;
            if ArtifactName::from_archive_path(&path)? != name {
                return Err(ripuh::RipuhError::Validation(
                    "canonical artifact path has different release metadata".to_owned(),
                ));
            }
            let digest = sha256_file(&path)?;
            let inspected = inspect_artifact(&path, &name, &digest)?;
            // W4.2a can validate metadata assertions on canonical input; generation
            // and metadata injection belong to W4.2f, never silently rewrite it.
            let manifest = inspected.manifest;
            for (label, supplied, actual) in [
                (
                    "version",
                    args.version.as_deref(),
                    Some(manifest.version.as_str()),
                ),
                (
                    "runtime",
                    args.runtime.as_deref(),
                    Some(manifest.runtime.as_str()),
                ),
                (
                    "configuration",
                    args.configuration.as_deref(),
                    Some(manifest.configuration.as_str()),
                ),
                (
                    "git-commit",
                    args.git_commit.as_deref(),
                    manifest.git_commit.as_deref(),
                ),
            ] {
                if supplied.is_some() && supplied != actual {
                    return Err(ripuh::RipuhError::Validation(format!(
                        "--{label} conflicts with canonical artifact manifest"
                    )));
                }
            }
            let identity = parse_optional_identity(args.identity.identity)?;
            with_dev(|dev| {
                let artifact = dev.upload(host, &path, identity.as_ref())?;
                println!(
                    "{host}/{app}: uploaded {} and published {}",
                    args.artifact.display(),
                    artifact.ready_filename()
                );
                Ok(())
            })
        }
        AppCommand::Version { command } => {
            if let VersionCommand::Set { version, .. } = command {
                ReleaseId::parse(version)?;
            }
            pending("remote version management", "W4.2g")
        }
        _ => pending("remote application management", "W4.2e"),
    }
}

fn parse_optional_identity(identity: Option<String>) -> ripuh::Result<Option<DeployIdentityName>> {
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

    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal() && !non_interactive;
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
    if io::stdin().read_line(&mut line)? == 0 {
        return Err(ripuh::RipuhError::Message("input cancelled".to_owned()));
    }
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
