//! Hierarchical workstation CLI. All remote operations delegate to the dev layer.
//! Host profiles select typed admin transport or restricted upload; interactive SSH is explicit.

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use ripuh::app::AppName;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::deployment::ReleaseId;
use ripuh::dev::{
    AdminAccess, AdminCredentials, AdminRequest, ApplicationRequest, EdgeRequest, DevPaths, HostProfile, HostProfileName, InitialAuth, InitOptions, RemoteModules, RipuhDev, UploadMetadata,
    authorise_admin_key, create_admin_keypair, default_ssh_directory, inspect_bootstrap_package, probe_bootstrap, verify_bootstrap_key, verify_bootstrap_sudo,
};
use ripuh::edge::{EdgeHost, EdgeRoute, RawEdgeRoute, TlsMode, validate_email};
use ripuh::util::command::ProcessCommandRunner;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

const ROOT_GUIDANCE: &str = "Server scope: ripuhdev <server> <command>
Application scope: ripuhdev <server> <app> <command>

Append --help at any command level for context-specific guidance.\nFor a guide on quickstarting RIPUH, run `ripuhdev --quickstart`.\n\nUbuntu remote administration and deployment are implemented. Windows remote parity and remote distribution downloads are not yet available.\nThe former flat CLI has been replaced.";
const ROOT_RESERVED: &[&str] = &["util", "servers", "help"];
const SERVER_RESERVED: &[&str] = &[
    "status",
    "doctor",
    "ssh",
    "update",
    "credentials",
    "identity",
    "service",
    "edge",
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
    /// Manage a named server. Example: ripuhdev example-remote --help
    #[command(external_subcommand)]
    Server(Vec<OsString>),
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "Keep command variants shaped for CLI parsing and dispatch"
)]
enum UtilCommand {
    /// Guide a new Ubuntu server through SSH trust and installation, or use explicit flags.
    #[command(after_help = "Example: ripuhdev util bootstrap example-remote --host 192.0.2.10 --identity example-deploy --server-package ./ripuh_1.0.0_linux-x64.tar.gz --skip-system-upgrade")]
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
    /// Local server profile, e.g. example-remote. Omit to start the interactive wizard.
    profile: Option<String>,
    /// Remote SSH address: hostname or IP, without a scheme or port.
    #[arg(long, requires = "profile")]
    host: Option<String>,
    /// SSH port (1–65535).
    #[arg(long, default_value_t = 22)]
    port: u16,
    /// Local restricted deployment key name, e.g. example-deploy.
    #[arg(long, requires = "profile")]
    identity: Option<String>,
    #[command(flatten)]
    admin: AdminArgs,
    /// Local RIPUH server .tar.gz matching the remote architecture; remote downloads are not implemented.
    #[arg(long)]
    server_package: Option<PathBuf>,
    /// Skip OS upgrades; install only missing base dependencies.
    #[arg(long)]
    skip_system_upgrade: bool,
    /// Install a locally managed Cloudflare tunnel from a local JSON file (not cert.pem or a token).
    #[arg(long, conflicts_with_all = ["nginx", "auto_tls", "tls_email", "no_edge"])]
    cloudflare_credentials: Option<PathBuf>,
    /// Skip provider prompts; preserve any existing provider on reinstall.
    #[arg(long, conflicts_with_all = ["nginx", "auto_tls", "tls_email"])]
    no_edge: bool,
    /// Install RIPUH's optional Nginx edge module.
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
    /// Local administrator SSH private key path (not the .pub file).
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
            direct: false,
        }
    }
}

#[derive(Subcommand, Debug)]
enum ServersCommand {
    /// List locally configured profiles.
    List,
    /// Register a local profile without installing anything remotely.
    Add {
        /// Local profile name, e.g. example-remote.
        profile: String,
        /// Remote SSH hostname or IP, without scheme or port.
        #[arg(long)]
        host: String,
        /// SSH port (1–65535).
        #[arg(long, default_value_t = 22)]
        port: u16,
        /// Local restricted deployment identity name, e.g. example-deploy.
        #[arg(long)]
        identity: String,
    },
    /// Remove a local profile. Remote authorisation is unchanged.
    Remove {
        /// Local profile name, e.g. example-remote.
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
    reason = "Keep command variants shaped for CLI parsing and dispatch"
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
    /// Run remote host diagnostics.
    Doctor(AdminArgs),
    /// Open an interactive administrator SSH shell (no automatic sudo).
    Ssh(AdminArgs),
    /// Update the installed server from a local distribution without reauthorising keys.
    #[command(after_help = "Example: ripuhdev example-remote update --server-package ./dist/ripuh/latest/linux-x64/ripuh_latest_linux-x64.tar.gz")]
    Update {
        /// Local RIPUH server .tar.gz distribution matching the remote architecture.
        #[arg(long)]
        server_package: PathBuf,
        #[command(flatten)]
        admin: AdminArgs,
    },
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
    /// Manage registered remote applications.
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    /// Manage public routing and TLS using administrator SSH.
    Edge {
        #[command(subcommand)]
        command: EdgeCommand,
    },
    /// Manage a named application. Example: ripuhdev example-remote example-api --help
    #[command(external_subcommand)]
    App(Vec<OsString>),
}

#[derive(Subcommand, Debug)]
enum CredentialsCommand {
    /// Store a username and private-key path, not key contents.
    #[command(after_help = "Example: ripuhdev example-remote credentials store example-admin ~/.ssh/example-admin")]
    Store {
        /// Administrator SSH login name.
        user: String,
        /// Local SSH private key path (not the .pub file).
        path: PathBuf,
    },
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
    reason = "Keep command variants shaped for CLI parsing and dispatch"
)]
enum ServiceCommand {
    /// List registered applications.
    List(AdminArgs),
    /// Register from an existing TOML configuration.
    Add {
        /// Application name, e.g. example-api.
        app: String,
        /// Path to a TOML application definition on the machine running this command.
        #[arg(long)]
        from: PathBuf,
        /// Optional initial private environment file (KEY=VALUE).
        #[arg(long)]
        environment_from: Option<PathBuf>,
        /// Skip interactive confirmation.
        #[arg(long)]
        non_interactive: bool,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Create a service with an editor and confirmation.
    Create {
        /// Application name, e.g. example-api.
        app: String,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Remove a registered service.
    Remove {
        /// Application name, e.g. example-api.
        app: String,
        #[command(flatten)]
        admin: AdminArgs,
    },
}

#[derive(Subcommand, Debug)]
enum EdgeCommand {
    /// Show provider and native service state.
    Status(AdminArgs),
    /// List routes (legacy native spelling of route list).
    Routes(AdminArgs),
    /// Install an available provider; never switches an existing provider.
    Install {
        #[command(subcommand)]
        command: EdgeInstallCommand,
    },
    /// Unplug the selected provider, keeping routes for reinstallation.
    #[command(after_help = "Example: ripuhdev example-remote edge uninstall nginx\nInterrupts public routing; preserves packages, applications, and desired routes.")]
    Uninstall {
        /// Expected provider: nginx or cloudflare. Omit to unplug the selected provider.
        provider: Option<String>,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Manage public hostnames and their loopback upstreams.
    Route {
        #[command(subcommand)]
        command: EdgeRouteCommand,
    },
    /// Validate the active provider configuration.
    Test(AdminArgs),
    /// Reload the active provider configuration.
    Reload(AdminArgs),
    /// Manage local certificates where supported by the selected provider.
    Tls {
        #[command(subcommand)]
        command: EdgeTlsCommand,
    },
}

#[derive(Subcommand, Debug)]
enum EdgeInstallCommand {
    /// Install a locally managed Cloudflare Tunnel using its tunnel JSON.
    #[command(after_help = "Example: ripuhdev example-remote edge install cloudflare --credentials ./example-tunnel.json\nUse tunnel-specific JSON, not cert.pem or a remotely managed tunnel token.")]
    Cloudflare {
        /// Path to a tunnel credentials JSON file on this workstation.
        #[arg(long)]
        credentials: PathBuf,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Install or repair Nginx; optionally enable Certbot.
    #[command(after_help = "Example: ripuhdev example-remote edge install nginx --tls-email admin@example.com")]
    Nginx {
        /// Enable automatic TLS using this ACME account email.
        #[arg(long, alias = "email")]
        tls_email: Option<String>,
        #[command(flatten)]
        admin: AdminArgs,
    },
}

#[derive(Subcommand, Debug)]
enum EdgeRouteCommand {
    /// List registered routes.
    List(AdminArgs),
    /// Add a hostname and loopback upstream.
    #[command(after_help = "Example: ripuhdev example-remote edge route add api.example.com --app example-api --upstream http://127.0.0.1:8080 --tls none")]
    Add(EdgeRouteArgs),
    /// Update a route using the existing replacement semantics.
    #[command(after_help = "Example: ripuhdev example-remote edge route edit api.example.com --app example-api --upstream http://127.0.0.1:8080 --tls none")]
    Edit(EdgeRouteArgs),
    /// Display the stored route definition.
    Show {
        /// Registered DNS hostname, e.g. api.example.com.
        host: String,
        #[command(flatten)] admin: AdminArgs,
    },
    /// Remove a public route.
    Remove {
        /// Registered DNS hostname, e.g. api.example.com.
        host: String,
        #[command(flatten)] admin: AdminArgs,
    },
}

#[derive(Args, Debug)]
struct EdgeRouteArgs {
    /// DNS hostname without scheme, port or wildcard, e.g. api.example.com.
    host: String,
    /// Name of an existing registered application, e.g. example-api.
    #[arg(long)]
    app: String,
    /// HTTP loopback URL with explicit port (1–65535), no path/query/fragment. Example: http://127.0.0.1:8080.
    #[arg(long)]
    upstream: String,
    /// TLS policy: none or auto. Cloudflare manages public TLS for either; Nginx auto requires Certbot.
    #[arg(long, default_value = "none")]
    tls: String,
    #[command(flatten)]
    admin: AdminArgs,
}

impl EdgeRouteArgs {
    fn into_request(self, replace: bool) -> ripuh::Result<(EdgeRequest, AdminArgs)> {
        let route = EdgeRoute::validate(RawEdgeRoute {
            schema: 1, host: self.host, app: self.app, upstream: self.upstream,
            tls: TlsMode::parse(&self.tls)?,
        })?;
        Ok((EdgeRequest::RoutePut { route, replace }, self.admin))
    }
}

#[derive(Subcommand, Debug)]
enum EdgeTlsCommand {
    /// Issue the certificate for an automatic-TLS route.
    Issue {
        /// Registered hostname with tls=auto, e.g. api.example.com.
        host: String,
        #[command(flatten)] admin: AdminArgs,
    },
    /// Run the selected provider's certificate renewal operation.
    Renew {
        /// Test renewal without applying new certificates.
        #[arg(long)] dry_run: bool,
        #[command(flatten)] admin: AdminArgs,
    },
}

#[derive(Parser, Debug)]
#[command(
    about = "Manage a RIPUH application",
    after_help = "Uploads use restricted deploy credentials. Administrative operations use admin SSH. Version selection uses administrative SSH.",
    disable_help_subcommand = true
)]
struct AppCli {
    #[command(subcommand)]
    command: AppCommand,
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "Keep command variants shaped for CLI parsing and dispatch"
)]
enum AppCommand {
    /// Report native service state.
    Status(AdminArgs),
    /// Start the application.
    Start(AdminArgs),
    /// Stop the application.
    Stop(AdminArgs),
    /// Restart the application.
    Restart(AdminArgs),
    /// Enable startup at boot without starting the service.
    Enable(AdminArgs),
    /// Disable startup at boot without stopping the service.
    Disable(AdminArgs),
    /// Upload an ordinary or canonical gzip tar archive using restricted deployment access.
    #[command(after_help = "Example: ripuhdev example-remote example-api upload ./example-api.tar.gz --version 1.2.3 --runtime linux-x64")]
    Upload(UploadArgs),
    /// Read or follow application logs.
    Logs {
        /// Stream new log entries until interrupted.
        #[arg(short, long)]
        follow: bool,
        /// Number of recent log lines.
        #[arg(short = 'n', long)]
        lines: Option<u32>,
        /// Native journal timestamp or relative time (e.g. "10 minutes ago").
        #[arg(long)]
        since: Option<String>,
        #[command(flatten)]
        admin: AdminArgs,
    },
    /// Validate application configuration.
    Validate(AdminArgs),
    /// Display or edit application configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Edit the private runtime environment through administrator SSH.
    Env {
        #[command(subcommand)]
        command: EnvCommand,
    },
    /// Inspect and select immutable releases.
    Version {
        #[command(subcommand)]
        command: VersionCommand,
    },
}

#[derive(Args, Debug)]
struct UploadArgs {
    /// Gzip tar archive path, or '-' to read the archive from stdin.
    artifact: PathBuf,
    /// Release ID (default: unique UTC timestamp-based ID for ordinary archives).
    #[arg(long)]
    version: Option<String>,
    /// Optional hexadecimal Git commit metadata (7–64 characters).
    #[arg(long)]
    git_commit: Option<String>,
    /// Target runtime (default: cached server runtime or existing manifest).
    #[arg(long)]
    runtime: Option<String>,
    /// Informational build label (defaults to Release for generated manifests).
    #[arg(long)]
    configuration: Option<String>,
    #[command(flatten)]
    identity: IdentityArgs,
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "Keep command variants shaped for CLI parsing and dispatch"
)]
enum ConfigCommand {
    /// Show trusted server-side configuration.
    Show(AdminArgs),
    /// Edit through a local editor and confirm the change.
    Edit(AdminArgs),
}

#[derive(Subcommand, Debug)]
enum EnvCommand {
    /// Edit KEY=VALUE entries in the server's editor over an interactive SSH session.
    #[command(after_help = "Example: ripuhdev example-remote example-api env edit --restart-now")]
    Edit {
        /// Restart the service after saving a changed environment (may start a stopped service).
        #[arg(long)]
        restart_now: bool,
        #[command(flatten)]
        admin: AdminArgs,
    },
}

#[derive(Subcommand, Debug)]
#[allow(
    dead_code,
    reason = "Keep command variants shaped for CLI parsing and dispatch"
)]
enum VersionCommand {
    /// List retained releases and recorded native execution outcomes.
    List(AdminArgs),
    /// Show selected and running releases.
    Current(AdminArgs),
    /// Select a retained release; optionally restart immediately.
    #[command(after_help = "Example: ripuhdev example-remote example-api version set 1.2.3 --restart-now")]
    Set {
        /// Existing immutable release ID, e.g. 1.2.3.
        version: String,
        /// Restart immediately; otherwise keep the current process running until its next start.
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
        let code = match error {
            ripuh::RipuhError::RemoteAdministration { code, .. } => code,
            _ => 1,
        };
        std::process::exit(code);
    }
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
    let app = AppName::parse(value)?;
    ripuh::dev::validate_admin_app_scope(&app)?;
    Ok(app)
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

fn run_bootstrap(
    dev: &RipuhDev<'_, ProcessCommandRunner>,
    args: BootstrapArgs,
) -> ripuh::Result<()> {
    if args.profile.is_none() {
        if args.non_interactive || args.admin.admin_user.is_some() || args.admin.admin_identity.is_some()
            || args.admin.admin_ssh_host.is_some() || args.admin.admin_port.is_some()
            || args.admin.no_stored_credentials || args.server_package.is_some()
            || args.nginx || args.auto_tls || args.tls_email.is_some() || args.cloudflare_credentials.is_some() || args.no_edge
            || args.skip_system_upgrade || args.port != 22 {
            return Err(ripuh::RipuhError::Validation("explicit bootstrap flags require a profile name; run util bootstrap without arguments for the wizard".to_owned()));
        }
        return run_interactive_bootstrap(dev);
    }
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
        args.cloudflare_credentials,
        args.non_interactive || args.no_edge,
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

fn prompt_default(label: &str, default: &str) -> ripuh::Result<String> {
    print!("{label} [{default}]: ");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err(ripuh::RipuhError::Message("input cancelled".to_owned()));
    }
    let value = line.trim();
    Ok(if value.is_empty() { default.to_owned() } else { value.to_owned() })
}

fn choose(label: &str, default: &str, available: &[&str]) -> ripuh::Result<String> {
    loop {
        let value = prompt_default(label, default)?;
        if available.contains(&value.as_str()) {
            return Ok(value);
        }
        println!("That option is unavailable. Select {}.", available.join(" or "));
    }
}

fn existing_key() -> ripuh::Result<PathBuf> {
    let path = PathBuf::from(prompt_line("Existing private key path (absolute or relative; no shell expansion)")?);
    path.canonicalize().map_err(|error| ripuh::error::io_error(path, error))
}

fn public_path(private: &std::path::Path) -> PathBuf {
    let mut public = private.as_os_str().to_owned();
    public.push(".pub");
    PathBuf::from(public)
}

fn run_interactive_bootstrap(dev: &RipuhDev<'_, ProcessCommandRunner>) -> ripuh::Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(ripuh::RipuhError::Validation("interactive bootstrap requires a terminal; use util bootstrap <profile> with explicit flags for automation".to_owned()));
    }
    // Guided SSH and key creation use the same real OpenSSH process boundary as
    // the explicit installer. OpenSSH prompts directly on the terminal.
    let runner = ProcessCommandRunner;
    println!("RIPUH Server Bootstrap\n----------------------");
    let name = server_name(prompt_line("Server name")?)?;
    if dev.paths().host_file(&name).exists() {
        return Err(ripuh::RipuhError::Validation(format!("server profile '{name}' already exists; use explicit bootstrap to reinstall or select a new profile")));
    }
    let host = prompt_line("Hostname or IP")?;
    let port = prompt_default("SSH port", "22")?.parse::<u16>().map_err(|_| ripuh::RipuhError::Validation("invalid SSH port".to_owned()))?;
    let user = prompt_line("Administrator username")?;
    let identity = DeployIdentityName::parse(prompt_default("Deployment identity", "default")?)?;
    let mut profile = HostProfile::new(&name, host, port, &identity)?;
    println!("Initial authentication:\n  1. Username and password\n  2. Existing SSH keypair\n  3. SSH agent");
    let auth = match choose("Select", "1", &["1", "2", "3"])?.as_str() {
        "1" => InitialAuth::Password,
        "2" => InitialAuth::Key(existing_key()?),
        _ => InitialAuth::Agent,
    };
    println!("Connecting to {}. Verify the SSH host fingerprint against the server console before accepting it.", profile.host);
    let runtime = probe_bootstrap(&runner, &profile, &user, &auth)?;
    profile.platform = Some(ripuh::platform::HostPlatform::Linux);
    profile.runtime = Some(runtime.clone());
    println!("Detected server: Ubuntu ({runtime})");
    println!("Administrative keypair:\n  1. Generate new credentials\n  2. Use existing credentials");
    let default = if matches!(&auth, InitialAuth::Key(_)) { "2" } else { "1" };
    let generate = choose("Select", default, &["1", "2"])? == "1";
    let mut generation = None;
    let private = if generate {
        let default_name = format!("{name}-admin");
        let key_name = prompt_default("Credential name", &default_name)?;
        HostProfileName::parse(key_name.clone())?;
        let default_directory = default_ssh_directory()?;
        let directory = PathBuf::from(prompt_default("Storage directory", &default_directory.to_string_lossy())?);
        let private = directory.join(&key_name);
        if private.exists() || public_path(&private).exists() {
            return Err(ripuh::RipuhError::Validation("credential already exists; rerun bootstrap and select existing credentials to retry without regenerating keys".to_owned()));
        }
        let no_passphrase = !prompt_yes_no("Protect private key with a passphrase?", true)?;
        generation = Some((key_name, directory, no_passphrase));
        private
    } else if let InitialAuth::Key(key) = &auth {
        if prompt_yes_no("Reuse the initial administrator key?", true)? { key.clone() } else { existing_key()? }
    } else {
        existing_key()?
    };
    let already_authorised = matches!(&auth, InitialAuth::Key(key) if key == &private);
    if !generate && !already_authorised && !public_path(&private).is_file() {
        return Err(ripuh::RipuhError::Validation("existing administrator key requires its adjacent .pub file".to_owned()));
    }
    println!("RIPUH distribution:\n  1. Latest stable release (not yet implemented)\n  2. Specific release      (not yet implemented)\n  3. Local distribution package");
    choose("Select", "3", &["3"])?;
    let package = PathBuf::from(prompt_line("Package path")?);
    let package = package.canonicalize().map_err(|error| ripuh::error::io_error(package, error))?;
    let version = inspect_bootstrap_package(&package, &runtime)?;
    let modules = resolve_modules(false, false, None, None, false)?;
    let skip_system_upgrade = !prompt_yes_no("Upgrade system packages?", false)?;
    let store = prompt_yes_no("Store administrator credential references?", true)?;
    println!("\nServer bootstrap transaction:");
    println!("  Server:        {name}\n  Address:       {}:{}\n  Administrator: {user}\n  Runtime:       {runtime}\n  Distribution:  RIPUH {version} ({})\n  Admin key:     {}\n  Deploy key:    {identity}\n  Edge:          {}\n  Auto TLS:      {}\n  Upgrade:       {}\n  Store refs:    {}", profile.host, profile.port, package.display(), private.display(), if modules.cloudflare_credentials.is_some() { "cloudflare" } else if modules.nginx { "nginx" } else { "none (preserve existing)" }, modules.auto_tls, !skip_system_upgrade, store);
    if let Some(email) = &modules.tls_email { println!("  ACME email:    {email}"); }
    if modules.cloudflare_credentials.is_some() { println!("  Tunnel:        local JSON credential (private import)"); }
    if !already_authorised { println!("  Authorise administrator public key: yes"); }
    println!("Host trust may already have been recorded by OpenSSH; no installation or key authorisation has occurred.");
    if !prompt_yes_no("Confirm:\n", false)? {
        println!("Bootstrap cancelled. No server installation or key authorisation performed.");
        return Ok(());
    }
    let private = if let Some((key_name, directory, no_passphrase)) = generation {
        let (private, _) = create_admin_keypair(&runner, &key_name, &directory, no_passphrase)?;
        println!("Administrator key created: {}", private.display());
        private
    } else { private };
    let result = (|| -> ripuh::Result<()> {
        if !already_authorised {
            println!("Authorising administrator public key (initial authentication may prompt again)...");
            authorise_admin_key(&runner, &profile, &user, &auth, &public_path(&private))?;
        }
        println!("Verifying independent administrator key authentication...");
        verify_bootstrap_key(&runner, &profile, &user, &private)?;
        println!("Verifying administrator sudo access...");
        verify_bootstrap_sudo(&runner, &profile, &user, &private)?;
        if store {
            profile.credentials.admin = Some(AdminCredentials { user: user.clone(), identity: private.clone() });
        }
        let admin = AdminAccess { user: Some(user), identity: Some(private.clone()), direct: true, ..Default::default() };
        println!("Installing RIPUH; SSH passphrase and sudo prompts may follow...");
        dev.init_prepared(profile, &admin, InitOptions { server_package: Some(&package), skip_system_upgrade, modules })?;
        Ok(())
    })();
    if result.is_err() {
        eprintln!("Bootstrap did not complete. Keep the administrator key at {} and retry with existing credentials. Any remote public-key authorisation or partial installation is retained; no new ready profile was published.", private.display());
    }
    result?;
    println!("{name}: RIPUH host ready");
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
            println!("Runtime:          {}", profile.runtime.as_deref().unwrap_or("unknown"));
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
        ServerCommand::Ssh(admin) => {
            if !admin_terminal() {
                return Err(ripuh::RipuhError::Validation("ssh requires an interactive terminal".into()));
            }
            dev.admin_shell(host, &admin.access())?;
        }
        ServerCommand::Update { server_package, admin } => dev.update_server(host, &admin.access(), &server_package, admin_terminal())?,
        ServerCommand::Doctor(admin) => dev.administer(host, &admin.access(), &AdminRequest::Doctor, admin_terminal())?,
        ServerCommand::Edge { command } => run_remote_edge(dev, host, command)?,
        ServerCommand::Service { command } => {
            match command {
                ServiceCommand::List(admin) => dev.administer(host, &admin.access(), &AdminRequest::List, admin_terminal())?,
                ServiceCommand::Add { app, from, environment_from, non_interactive, admin } => {
                    let app = app_name(app)?;
                    let bytes = read_service_file(&from)?;
                    let environment = environment_from.as_deref().map(read_service_file).transpose()?;
                    if !non_interactive { require_service_terminal()?; }
                    let access = admin.access();
                    let validated = dev.preflight_registration(host, &access, &app, &bytes, environment.as_deref())?;
                    print_service_summary(host, &app, &validated.stdout_string(), false, environment.is_some());
                    if non_interactive || confirm_service()? {
                        dev.commit_registration(host, &access, &app, &bytes, environment.as_deref(), admin_terminal() && !non_interactive)?;
                    } else { println!("Service creation cancelled."); }
                }
                ServiceCommand::Create { app, admin } => {
                    let app = app_name(app)?;
                    require_service_terminal()?;
                    let access = admin.access();
                    let template = dev.capture_administration(host, &access, &AdminRequest::Template { app: app.clone() })?;
                    edit_service(dev, host, &access, &app, &template.stdout, false)?;
                }
                ServiceCommand::Remove { app, admin } => {
                    let app = app_name(app)?;
                    require_service_terminal()?;
                    println!("Service removal transaction:\n  Server: {host}\n  Application: {app}\n  Stop and unregister; application files and home are retained.");
                    if confirm_service()? {
                        dev.administer(host, &admin.access(), &AdminRequest::Remove { app }, admin_terminal())?;
                    } else { println!("Service removal cancelled."); }
                }
            }
        }
        ServerCommand::App(_) => unreachable!("application scope parsed before server dispatch"),
    }
    Ok(())
}

fn run_remote_edge<R: ripuh::util::command::CommandRunner>(
    dev: &RipuhDev<'_, R>, host: &HostProfileName, command: EdgeCommand,
) -> ripuh::Result<()> {
    let (request, admin) = match command {
        EdgeCommand::Status(admin) => (EdgeRequest::Status, admin),
        EdgeCommand::Routes(admin) => (EdgeRequest::RouteList, admin),
        EdgeCommand::Test(admin) => (EdgeRequest::Test, admin),
        EdgeCommand::Reload(admin) => (EdgeRequest::Reload, admin),
        EdgeCommand::Uninstall { provider, admin } => {
            let provider = provider.as_deref().map(ripuh::edge::EdgeProviderKind::parse_installed).transpose()?;
            (EdgeRequest::Uninstall { provider }, admin)
        }
        EdgeCommand::Install { command: EdgeInstallCommand::Cloudflare { credentials, admin } } =>
            return dev.install_cloudflare(host, &admin.access(), &credentials, admin_terminal()),
        EdgeCommand::Install { command: EdgeInstallCommand::Nginx { tls_email, admin } } =>
            (EdgeRequest::InstallNginx { tls_email }, admin),
        EdgeCommand::Route { command } => match command {
            EdgeRouteCommand::List(admin) => (EdgeRequest::RouteList, admin),
            EdgeRouteCommand::Add(args) => args.into_request(false)?,
            EdgeRouteCommand::Edit(args) => args.into_request(true)?,
            EdgeRouteCommand::Show { host, admin } => (EdgeRequest::RouteShow { host: EdgeHost::parse(host)? }, admin),
            EdgeRouteCommand::Remove { host, admin } => (EdgeRequest::RouteRemove { host: EdgeHost::parse(host)? }, admin),
        },
        EdgeCommand::Tls { command } => match command {
            EdgeTlsCommand::Issue { host, admin } => (EdgeRequest::TlsIssue { host: EdgeHost::parse(host)? }, admin),
            EdgeTlsCommand::Renew { dry_run, admin } => (EdgeRequest::TlsRenew { dry_run }, admin),
        },
    };
    dev.administer(host, &admin.access(), &AdminRequest::Edge(request), admin_terminal())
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

fn admin_terminal() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

fn remote_application(host: &HostProfileName, app: &AppName, admin: AdminArgs, operation: ApplicationRequest) -> ripuh::Result<()> {
    with_dev(|dev| dev.administer(host, &admin.access(), &AdminRequest::Application { app: app.clone(), operation }, admin_terminal()))
}

fn run_app(host: &HostProfileName, app: &AppName, command: AppCommand) -> ripuh::Result<()> {
    match command {
        AppCommand::Upload(args) => {
            if args.artifact.as_os_str() == "-" && io::stdin().is_terminal() {
                return Err(ripuh::RipuhError::Validation("upload - requires a gzip tar archive on stdin (pipe or redirect a file)".into()));
            }
            let identity = parse_optional_identity(args.identity.identity)?;
            let metadata = UploadMetadata {
                version: args.version, git_commit: args.git_commit,
                runtime: args.runtime, configuration: args.configuration,
            };
            with_dev(|dev| {
                let artifact = dev.upload_application(host, app, &args.artifact, &mut io::stdin().lock(), &metadata, identity.as_ref())?;
                println!("{host}/{app}: uploaded {} and published {} (release {}; server deployment is asynchronous)", artifact.archive_filename(), artifact.ready_filename(), artifact.release);
                Ok(())
            })
        }
        AppCommand::Status(admin) => remote_application(host, app, admin, ApplicationRequest::Status),
        AppCommand::Start(admin) => remote_application(host, app, admin, ApplicationRequest::Start),
        AppCommand::Stop(admin) => remote_application(host, app, admin, ApplicationRequest::Stop),
        AppCommand::Restart(admin) => remote_application(host, app, admin, ApplicationRequest::Restart),
        AppCommand::Enable(admin) => remote_application(host, app, admin, ApplicationRequest::Enable),
        AppCommand::Disable(admin) => remote_application(host, app, admin, ApplicationRequest::Disable),
        AppCommand::Logs { follow, lines, since, admin } => remote_application(host, app, admin, ApplicationRequest::Logs { follow, lines, since }),
        AppCommand::Validate(admin) => remote_application(host, app, admin, ApplicationRequest::Validate),
        AppCommand::Config { command: ConfigCommand::Show(admin) } => remote_application(host, app, admin, ApplicationRequest::Config),
        AppCommand::Config { command: ConfigCommand::Edit(admin) } => {
            require_service_terminal()?;
            with_dev(|dev| {
                let access = admin.access();
                let current = dev.capture_administration(host, &access, &AdminRequest::Application { app: app.clone(), operation: ApplicationRequest::Config })?;
                edit_service(dev, host, &access, app, &current.stdout, true)
            })
        }
        AppCommand::Env { command: EnvCommand::Edit { restart_now, admin } } => {
            if !admin_terminal() { return Err(ripuh::RipuhError::Validation("env edit requires an interactive terminal".into())); }
            with_dev(|dev| dev.edit_environment(host, &admin.access(), app, restart_now))
        }
        AppCommand::Version { command } => match command {
            VersionCommand::List(admin) => remote_application(host, app, admin, ApplicationRequest::VersionList),
            VersionCommand::Current(admin) => remote_application(host, app, admin, ApplicationRequest::VersionCurrent),
            VersionCommand::Set { version, restart_now, admin } => remote_application(host, app, admin, ApplicationRequest::VersionSet { release: ReleaseId::parse(version)?, restart_now }),
        },
    }
}

fn require_service_terminal() -> ripuh::Result<()> {
    if !admin_terminal() {
        return Err(ripuh::RipuhError::Validation("service confirmation requires an interactive terminal; use service add --non-interactive for automation".into()));
    }
    Ok(())
}

fn confirm_service() -> ripuh::Result<bool> {
    println!("Confirm:");
    prompt_yes_no("", false)
}

fn read_service_file(path: &std::path::Path) -> ripuh::Result<Vec<u8>> {
    use std::io::Read;
    if !std::fs::metadata(path)?.is_file() {
        return Err(ripuh::RipuhError::Validation("configuration must be a regular file".into()));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err(ripuh::RipuhError::Validation("configuration exceeds 1 MiB".into()));
    }
    Ok(bytes)
}

fn print_service_summary(host: &HostProfileName, app: &AppName, canonical: &str, edit: bool, environment: bool) {
    println!("Service {} transaction:", if edit { "configuration" } else { "creation" });
    println!("  Server: {host}\n  Application: {app}\n\n{canonical}");
    if edit { println!("The service will not restart automatically."); }
    else { println!("The service is enabled at boot; upload an initial release before starting it.\nEnvironment file: {}.\nPublic routing: not configured by this transaction.", if environment { "provided (contents hidden; existing files will not be overwritten)" } else { "empty by default (existing files retained)" }); }
}

fn edit_service<R: ripuh::util::command::CommandRunner>(dev: &RipuhDev<'_, R>, host: &HostProfileName, access: &AdminAccess, app: &AppName, initial: &[u8], edit: bool) -> ripuh::Result<()> {
    // Store drafts under the user-only workstation configuration tree. No remote
    // provisioning occurs during editor interaction or validation.
    let draft = ripuh::dev::ConfigDraft::create(initial)?;
    loop {
        draft.open_editor()?;
        let bytes = match read_service_file(draft.path()) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("{error}");
                if prompt_yes_no("Reopen editor?", true)? { continue; }
                return Ok(());
            }
        };
        match dev.preflight_config(host, access, app, &bytes, edit) {
            Ok(validated) => {
                let environment = if !edit && prompt_yes_no("Configure an initial environment file?", false)? {
                    let env_draft = ripuh::dev::ConfigDraft::create_environment()?;
                    loop {
                        env_draft.open_editor()?;
                        let data = read_service_file(env_draft.path())?;
                        let result = std::str::from_utf8(&data).map_err(|_| ripuh::RipuhError::Validation("environment must be UTF-8".into())).and_then(ripuh::app::validate_environment_input);
                        match result {
                            Ok(()) => break Some(data),
                            Err(error) => {
                                eprintln!("{error}");
                                if !prompt_yes_no("Reopen environment editor?", true)? { return Ok(()); }
                            }
                        }
                    }
                } else { None };
                if let Some(environment) = environment.as_deref() {
                    dev.preflight_registration(host, access, app, &bytes, Some(environment))?;
                }
                print_service_summary(host, app, &validated.stdout_string(), edit, environment.is_some());
                if confirm_service()? {
                    if edit { dev.commit_config(host, access, app, &bytes, true, true)?; }
                    else { dev.commit_registration(host, access, app, &bytes, environment.as_deref(), true)?; }
                } else { println!("Service transaction cancelled."); }
                return Ok(());
            }
            Err(error) => {
                eprintln!("Configuration preflight failed: {error}");
                if !prompt_yes_no("Reopen editor?", true)? { return Ok(()); }
            }
        }
    }
}

fn parse_optional_identity(identity: Option<String>) -> ripuh::Result<Option<DeployIdentityName>> {
    identity.map(DeployIdentityName::parse).transpose()
}
fn resolve_modules(
    mut nginx: bool,
    mut auto_tls: bool,
    mut email: Option<String>,
    mut cloudflare_credentials: Option<PathBuf>,
    non_interactive: bool,
) -> ripuh::Result<RemoteModules> {
    if auto_tls {
        nginx = true;
    }

    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal() && !non_interactive;
    if interactive && !nginx && !auto_tls && cloudflare_credentials.is_none() {
        match choose("Edge provider (none/nginx/cloudflare)", "none", &["none", "nginx", "cloudflare"])?.as_str() {
            "nginx" => nginx = true,
            "cloudflare" => cloudflare_credentials = Some(PathBuf::from(prompt_line("Local tunnel JSON path (not cert.pem or a token; no shell expansion)")?)),
            _ => {}
        }
    }
    if let Some(path) = &cloudflare_credentials {
        ripuh::edge::read_tunnel_credentials(path)?;
        if nginx || auto_tls || email.is_some() {
            return Err(ripuh::RipuhError::Validation("Cloudflare credentials conflict with Nginx/Certbot options".into()));
        }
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
        cloudflare_credentials,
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
