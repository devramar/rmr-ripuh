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
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(name = "ripuh", about = "RIPUH native server management", version = crate::VERSION, after_help = "Application scope: ripuh <app> <command>\nAppend --help at any command level for context-specific guidance.", arg_required_else_help = true)]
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
    /// Manage registered applications.
    Service {
        #[command(subcommand)]
        command: NativeServiceCommand,
    },
    /// List registered applications and native service state (legacy spelling).
    #[command(hide = true)]
    List,
    /// Register an application and install its native service.
    #[command(hide = true)]
    Add(AddArgs),
    /// Remove an application registration and generated service.
    #[command(hide = true)]
    Remove(RemoveArgs),
    /// Print a default application definition without provisioning.
    #[command(hide = true)]
    Template { app: String },
    /// Validate a proposed registration or edit without provisioning.
    #[command(hide = true)]
    Preflight(ConfigFileArgs),
    /// Replace a registered application configuration.
    #[command(hide = true)]
    Configure(ConfigFileArgs),
    /// Manage trusted host-side lifecycle hooks.
    Hooks(HooksArgs),
    /// Manage named public keys authorised for restricted artifact uploads.
    DeployKeys(DeployKeysArgs),
    /// Inspect or run the automatic artifact updater.
    Updater(UpdaterArgs),
    /// Manage the selected edge provider, public routes and TLS.
    Edge(EdgeArgs),
    /// Address an application explicitly, including names reserved by the CLI.
    Application {
        /// Existing application name, e.g. example-api.
        app: String,
        #[command(subcommand)]
        command: AppCommand,
    },
    /// Application command in the form: ripuh <app> <command>.
    #[command(external_subcommand)]
    App(Vec<OsString>),
}

#[derive(Subcommand, Debug)]
enum NativeServiceCommand {
    /// List registered applications and native service state.
    List,
    /// Register a service from an existing TOML configuration.
    Add {
        /// Registered application name, e.g. example-api (new name for create/add).
        app: String,
        /// Path to a TOML application definition on the machine running this command.
        #[arg(long)]
        from: PathBuf,
        /// Initial private environment file (KEY=VALUE).
        #[arg(long)]
        environment_from: Option<PathBuf>,
        /// Skip confirmation for automation.
        #[arg(long)]
        non_interactive: bool,
    },
    /// Create a service with a local editor and confirmation.
    Create {
        /// New application name, e.g. example-api.
        app: String,
    },
    /// Stop and unregister a service, retaining releases and persistent data.
    Remove {
        /// Existing application name, e.g. example-api.
        app: String,
    },
}

#[derive(Args, Debug)]
struct InstallArgs {
    /// Optional module-only install: edge (nginx), nginx, or auto-tls. Omit for base installation.
    module: Option<String>,
    /// Path to an OpenSSH public key (.pub) to authorize restricted artifact uploads.
    #[arg(long)]
    deploy_authorized_key: Option<PathBuf>,
    /// Name for the imported deployment identity, e.g. example-deploy.
    #[arg(long)]
    deploy_identity: Option<String>,
    /// Skip OS upgrades; install only missing base dependencies.
    #[arg(long)]
    skip_system_upgrade: bool,
    /// Suppress optional installation prompts.
    #[arg(long)]
    non_interactive: bool,
    /// Locally managed tunnel JSON on this host; conflicts with Nginx/Certbot. Not cert.pem or a token.
    #[arg(long, conflicts_with_all = ["nginx", "auto_tls", "email", "module"])]
    cloudflare_credentials: Option<PathBuf>,
    /// Install the optional Nginx edge module during base bootstrap.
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
    /// Registered application name, e.g. example-api (new name for create/add).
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
    /// Human-readable service description.
    #[arg(long)]
    description: Option<String>,
    /// Absolute installation directory for releases and persistent application data.
    #[arg(long)]
    install_root: Option<PathBuf>,
    /// Absolute path to the private runtime environment file.
    #[arg(long)]
    environment_file: Option<PathBuf>,
    /// Number of immutable releases to retain.
    #[arg(long)]
    keep_releases: Option<u32>,
}

#[derive(Args, Debug)]
struct ConfigFileArgs {
    /// Application name matching the configuration, e.g. example-api.
    app: String,
    /// Local TOML application definition.
    #[arg(long)]
    from: PathBuf,
    /// Optional local environment file (KEY=VALUE).
    #[arg(long)]
    environment_from: Option<PathBuf>,
    /// Validate against an existing application instead of a new registration.
    #[arg(long)]
    edit: bool,
}

#[derive(Args, Debug)]
struct RemoveArgs {
    /// Existing application name, e.g. example-api.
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
    /// Show provider and native service state.
    Status,
    /// List routes (legacy spelling of route list).
    Routes,
    /// Install an available provider; never switches an existing provider.
    Install {
        #[command(subcommand)]
        command: EdgeInstallCommand,
    },
    /// Unplug the selected provider, keeping routes for reinstallation.
    #[command(after_help = "Example: sudo ripuh edge uninstall nginx\nInterrupts public routing; preserves packages, applications, and desired routes.")]
    Uninstall {
        /// Expected provider: nginx or cloudflare. Omit to unplug the selected provider.
        provider: Option<String>,
    },
    /// Manage public hostnames and their loopback upstreams.
    Route {
        #[command(subcommand)]
        command: EdgeRouteCommand,
    },
    /// Validate the active provider configuration.
    Test,
    /// Reload the active provider configuration.
    Reload,
    /// Manage local certificates where supported by the selected provider.
    Tls {
        #[command(subcommand)]
        command: EdgeTlsCommand,
    },
}

#[derive(Subcommand, Debug)]
enum EdgeInstallCommand {
    /// Install a locally managed Cloudflare Tunnel using its tunnel JSON.
    #[command(after_help = "Example: sudo ripuh edge install cloudflare --credentials ./example-tunnel.json\nUse tunnel-specific JSON, not cert.pem or a remotely managed tunnel token.")]
    Cloudflare {
        /// Path to a tunnel credentials JSON file on this host.
        #[arg(long)]
        credentials: PathBuf,
    },
    /// Install or repair Nginx; optionally enable Certbot.
    #[command(after_help = "Example: sudo ripuh edge install nginx --tls-email admin@example.com")]
    Nginx {
        /// Enable automatic TLS using this ACME account email.
        #[arg(long, alias = "email")]
        tls_email: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum EdgeRouteCommand {
    /// List registered routes.
    List,
    /// Add a hostname and loopback upstream.
    #[command(after_help = "Example: ripuh edge route add api.example.com --app example-api --upstream http://127.0.0.1:8080 --tls none")]
    Add(EdgeRouteArgs),
    /// Update a route using the existing replacement semantics.
    #[command(after_help = "Example: ripuh edge route edit api.example.com --app example-api --upstream http://127.0.0.1:8080 --tls none")]
    Edit(EdgeRouteArgs),
    /// Display the stored route definition.
    Show {
        /// Registered DNS hostname, e.g. api.example.com.
        host: String,
    },
    /// Remove a public route.
    Remove {
        /// Registered DNS hostname, e.g. api.example.com.
        host: String,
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
}

#[derive(Subcommand, Debug)]
enum EdgeTlsCommand {
    /// Issue a local certificate for an automatic-TLS route (Nginx/Certbot only).
    Issue {
        /// Registered DNS hostname with tls=auto, e.g. api.example.com.
        host: String,
    },
    /// Renew local certificates (Nginx/Certbot only).
    Renew {
        /// Test renewal without applying new certificates.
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
    /// List registered deployment identities.
    List,
    /// Import a restricted upload public key.
    Add {
        /// Deployment identity name, e.g. example-deploy.
        identity: String,
        /// OpenSSH public key file (.pub), never the private key.
        public_key: PathBuf,
    },
    /// Revoke a registered deployment key.
    Remove {
        /// Deployment identity name, e.g. example-deploy.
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
        /// Registered hook UUID (from hooks list).
        id: String,
    },
    Add {
        /// Trusted executable hook script to copy into RIPUH storage.
        script: PathBuf,
        /// Lifecycle event, e.g. deploy.succeeded or service.started.
        #[arg(long)]
        event: String,
        /// Limit the hook to this application; omit for all applications.
        #[arg(long)]
        app: Option<String>,
        /// Hook ordering priority (lower numbers execute first).
        #[arg(long, default_value_t = 0)]
        order: i32,
        /// Maximum hook execution time in seconds.
        #[arg(long, default_value_t = 30)]
        timeout: u32,
    },
    Remove {
        /// Registered hook UUID (from hooks list).
        id: String,
    },
    Enable {
        /// Registered hook UUID (from hooks list).
        id: String,
    },
    Disable {
        /// Registered hook UUID (from hooks list).
        id: String,
    },
    Test {
        /// Registered hook UUID (from hooks list).
        id: String,
    },
}

#[derive(Parser, Debug)]
#[command(about = "Manage a local RIPUH application", disable_help_subcommand = true)]
struct AppInvocation {
    #[command(subcommand)]
    command: AppCommand,
}

#[derive(Subcommand, Debug)]
enum AppCommand {
    /// Show or edit trusted application configuration.
    Config {
        #[command(subcommand)]
        command: Option<NativeConfigCommand>,
    },
    /// Edit the private runtime environment of an existing service.
    Env {
        #[command(subcommand)]
        command: NativeEnvCommand,
    },
    /// Validate the registered application configuration.
    Validate,
    /// Report native service state.
    Status,
    /// Start the application.
    Start,
    /// Stop the application.
    Stop,
    /// Restart the application.
    Restart,
    /// Read native service logs (sudo may be required for journal access).
    Logs(LogArgs),
    /// Enable startup at boot without starting the service.
    Enable,
    /// Disable startup at boot without stopping the service.
    Disable,
    /// Prepare and deploy a local gzip tar archive (or stdin), synchronously.
    #[command(after_help = "Example: ripuh example-api upload ./example-api.tar.gz --version 1.2.3 --runtime linux-x64")]
    Upload(NativeUploadArgs),
    /// Deploy an already canonical .tar.gz artifact with its checksum.
    Deploy(DeployArgs),
    /// List installed immutable releases (legacy spelling).
    #[command(hide = true)]
    Releases,
    /// Activate a previous or explicitly named release (legacy spelling).
    #[command(hide = true)]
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
enum NativeConfigCommand {
    /// Show trusted configuration.
    Show,
    /// Edit configuration in a local editor and confirm.
    Edit,
}

#[derive(Subcommand, Debug)]
enum NativeEnvCommand {
    /// Edit KEY=VALUE entries with the host editor and confirm before saving.
    #[command(after_help = "Example: ripuh example-api env edit --restart-now")]
    Edit {
        /// Restart the service after saving a changed environment (may start a stopped service).
        #[arg(long)]
        restart_now: bool,
    },
}

#[derive(Args, Debug)]
struct NativeUploadArgs {
    /// Gzip tar archive path, or '-' to read the archive from stdin.
    artifact: PathBuf,
    /// Release ID (generated automatically if absent).
    #[arg(long)]
    version: Option<String>,
    /// Optional hexadecimal Git commit metadata.
    #[arg(long)]
    git_commit: Option<String>,
    /// Target runtime (defaults to this server's runtime).
    #[arg(long)]
    runtime: Option<String>,
    /// Informational build label (defaults to Release).
    #[arg(long)]
    configuration: Option<String>,
}

#[derive(Subcommand, Debug)]
enum VersionCommand {
    /// List retained versions and recorded native execution outcomes.
    List,
    /// Show selected and running releases.
    Current,
    /// Select a release; optionally restart immediately.
    #[command(after_help = "Example: ripuh example-api version set 1.2.3 --restart-now")]
    Set {
        /// Existing immutable release ID, e.g. 1.2.3.
        release: String,
        /// Restart immediately; otherwise keep the current process running until its next start.
        #[arg(long)]
        restart_now: bool,
    },
}

#[derive(Args, Debug)]
struct DeployArgs {
    /// Local canonical RIPUH artifact (.tar.gz).
    artifact: PathBuf,
    /// Optional checksum file; defaults to <artifact>.sha256.
    #[arg(long)]
    checksum: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct RollbackArgs {
    /// Retained release ID; omit for the previous release.
    release: Option<String>,
}

#[derive(Args, Debug)]
struct LogArgs {
    /// Stream new log entries until interrupted.
    #[arg(long, short = 'f')]
    follow: bool,
    /// Journal timestamp or relative time, e.g. "10 minutes ago".
    #[arg(long)]
    since: Option<String>,
    /// Number of recent log lines.
    #[arg(long, short = 'n')]
    lines: Option<u32>,
}

pub fn run() -> Result<()> {
    let command = match Cli::parse().command {
        Command::App(args) => {
            // Parse dynamic application help before touching server state.
            let mut args = args.into_iter();
            let app = args.next().and_then(|name| name.into_string().ok())
                .ok_or_else(|| RipuhError::Validation("application name must be UTF-8".into()))?;
            AppName::parse(app.clone())?;
            let bin = format!("ripuh {app}");
            let matches = AppInvocation::command().bin_name(bin.clone())
                .get_matches_from(std::iter::once(OsString::from(bin)).chain(args));
            let invocation = AppInvocation::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
            Command::Application { app, command: invocation.command }
        }
        other => other,
    };
    match command {
        Command::Service { command } => run_native_service(command),
        other => run_platform(other),
    }
}

fn run_platform(command: Command) -> Result<()> {
    #[cfg(windows)]
    if crate::platform::HostPlatform::current() == crate::platform::HostPlatform::Windows {
        return run_windows(command);
    }
    run_linux(command)
}

fn require_terminal() -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(RipuhError::Validation("this operation requires an interactive terminal; use service add --non-interactive for automation".into()));
    }
    Ok(())
}

fn prompt_native(prompt: &str, default: bool) -> Result<bool> {
    let suffix = if default { "[Y/n]" } else { "[y/N]" };
    loop {
        print!("{prompt} {suffix} ");
        io::stdout().flush()?;
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer)? == 0 { return Ok(false); }
        match answer.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "" => return Ok(default),
            "n" | "no" => return Ok(false),
            _ => eprintln!("Please enter y or n."),
        }
    }
}

fn run_native_service(command: NativeServiceCommand) -> Result<()> {
    let paths = RipuhPaths::production();
    let registry = AppRegistry::new(paths.clone());
    match command {
        NativeServiceCommand::List => run_platform(Command::List),
        NativeServiceCommand::Add { app, from, environment_from, non_interactive } => {
            let name = AppName::parse(app)?;
            name.validate_cli_scope()?;
            if !non_interactive { require_terminal()?; }
            let raw = read_config_file(&name, &from)?;
            let environment = environment_from.as_deref().map(read_environment_file).transpose()?;
            let config = registry.validate_new(raw)?.to_raw();
            print_native_summary(&config, false, environment.is_some())?;
            if non_interactive || prompt_native("Confirm:\n", false)? {
                register_native(&paths, &config, environment)?;
            } else { println!("Service creation cancelled."); }
            Ok(())
        }
        NativeServiceCommand::Create { app } => {
            let name = AppName::parse(app)?;
            name.validate_cli_scope()?;
            edit_native_config(&registry, &name, false)
        }
        NativeServiceCommand::Remove { app } => {
            require_terminal()?;
            let name = AppName::parse(app)?;
            registry.load(&name)?;
            println!("Service removal transaction:\n  Application: {name}\n  Stop and unregister; application files and home are retained.");
            if prompt_native("Confirm:\n", false)? {
                run_platform(Command::Remove(RemoveArgs { app: name.to_string() }))
            } else { println!("Service removal cancelled."); Ok(()) }
        }
    }
}

fn register_native(paths: &RipuhPaths, config: &RawAppConfig, environment: Option<String>) -> Result<()> {
    #[cfg(windows)]
    {
        if environment.is_some() {
            return Err(RipuhError::UnsupportedPlatform("Windows initial environment configuration awaits W6 parity".into()));
        }
        use crate::platform::windows::{broker, protocol::Operation};
        broker::request(paths, Operation::Register(Box::new(config.clone())))?;
    }
    #[cfg(not(windows))]
    {
        let runner = ProcessCommandRunner;
        let privileged = PrivilegedClient::production(&runner, paths);
        if let Some(environment) = environment {
            privileged.install_app_with_environment(config, environment)?;
        } else {
            privileged.install_app(config)?;
        }
    }
    println!("registered {}; deploy an artifact before starting", config.name);
    Ok(())
}

fn print_native_summary(config: &RawAppConfig, edit: bool, environment: bool) -> Result<()> {
    println!("Service {} transaction:\n  Application: {}\n\n{}", if edit { "configuration" } else { "creation" }, config.name, toml::to_string_pretty(config)?);
    if edit { println!("The service will not restart automatically."); }
    else { println!("The service is enabled at boot; upload an initial release before starting it.\nEnvironment file: {}.\nPublic routing: not configured by this transaction.", if environment { "provided (contents hidden; existing files will not be overwritten)" } else { "empty by default (existing files retained)" }); }
    Ok(())
}

fn edit_native_config(registry: &AppRegistry, name: &AppName, edit: bool) -> Result<()> {
    require_terminal()?;
    let paths = registry.paths();
    if edit && paths.platform == crate::platform::HostPlatform::Windows {
        return Err(RipuhError::UnsupportedPlatform("Windows configuration editing awaits W6 parity".into()));
    }
    let initial = if edit { registry.raw_text(name)? } else { toml::to_string_pretty(&template(paths, name))? };
    let draft = crate::dev::ConfigDraft::create(initial.as_bytes())?;
    loop {
        draft.open_editor()?;
        let result = read_config_file(name, draft.path()).and_then(|raw| {
            if edit { registry.validate_edit(raw) } else { registry.validate_new(raw) }
        });
        let config = match result {
            Ok(config) => config.to_raw(),
            Err(error) => {
                eprintln!("Configuration preflight failed: {error}");
                if prompt_native("Reopen editor?", true)? { continue; }
                return Ok(());
            }
        };
        let environment = if !edit && paths.platform == crate::platform::HostPlatform::Linux && prompt_native("Configure an initial environment file?", false)? {
            let env_draft = crate::dev::ConfigDraft::create_environment()?;
            loop {
                env_draft.open_editor()?;
                match read_environment_file(env_draft.path()) {
                    Ok(text) => break Some(text),
                    Err(error) => {
                        eprintln!("{error}");
                        if !prompt_native("Reopen environment editor?", true)? { return Ok(()); }
                    }
                }
            }
        } else { None };
        print_native_summary(&config, edit, environment.is_some())?;
        if !prompt_native("Confirm:\n", false)? { println!("Service transaction cancelled."); return Ok(()); }
        if edit {
            let runner = ProcessCommandRunner;
            PrivilegedClient::production(&runner, paths).configure_app(&config)?;
            println!("updated {name}; restart explicitly to apply runtime changes");
        } else { register_native(paths, &config, environment)?; }
        return Ok(());
    }
}

fn edit_native_environment<R: CommandRunner>(name: &AppName, privileged: &PrivilegedClient<R>, restart_now: bool) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(RipuhError::Validation("env edit requires an interactive terminal".into()));
    }
    let snapshot = privileged.read_environment(name.as_str())?;
    let draft = crate::dev::ConfigDraft::create_environment_from(snapshot.text.as_bytes())?;
    loop {
        draft.open_editor()?;
        let text = match read_environment_file(draft.path()) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("Environment validation failed: {error}");
                if prompt_native("Reopen environment editor?", true)? { continue; }
                return Ok(());
            }
        };
        if text == snapshot.text {
            println!("Environment unchanged; service not restarted.");
            return Ok(());
        }
        println!("Update private environment for {name} (values hidden).");
        if restart_now { println!("The service will restart after saving (including if currently stopped)."); }
        else { println!("Changes take effect on the next service start or restart."); }
        if !prompt_native("Confirm:", false)? { println!("Environment edit cancelled."); return Ok(()); }
        privileged.replace_environment(name.as_str(), &crate::app::EnvironmentReplacement { revision: snapshot.revision, text })?;
        drop(draft);
        println!("Environment saved for {name}.");
        if restart_now {
            privileged.service_action("restart", name.as_str()).map_err(|error| RipuhError::Message(format!("Environment saved, but service restart failed: {error}")))?;
            println!("Restarted {name}; application correctness not checked.");
        }
        return Ok(());
    }
}

fn prepare_native_upload(name: &AppName, args: NativeUploadArgs) -> Result<crate::dev::PreparedArtifact> {
    if args.artifact.as_os_str() == "-" && io::stdin().is_terminal() {
        return Err(RipuhError::Validation("upload - requires a gzip tar archive on stdin".into()));
    }
    let metadata = crate::dev::UploadMetadata { version: args.version, git_commit: args.git_commit, runtime: args.runtime, configuration: args.configuration };
    crate::dev::prepare_local_upload(name, &args.artifact, &mut io::stdin().lock(), &metadata)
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
        Command::Application { app, command } => run_app_command(AppName::parse(app)?, command, &paths, &registry, &manager, &privileged)?,
        Command::App(_) | Command::Service { .. } => unreachable!("resolved before platform dispatch"),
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
            cloudflare_credentials: args.cloudflare_credentials,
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
            println!("Edge provider:   {}", status.provider);
            if status.provider == crate::edge::EdgeProviderKind::Cloudflare {
                println!("Cloudflare module: {}", installed_label(status.provider_installed));
                println!("Connector service: {}", if status.provider_active { "active" } else { "inactive" });
                println!("Public TLS:        managed by Cloudflare");
                println!("Routes:            {}", status.routes);
                return Ok(());
            }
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
            if status.provider == crate::edge::EdgeProviderKind::None && status.routes > 0 {
                println!("Route delivery:  inactive (saved routes retained)");
            }
        }
        EdgeCommand::Routes => print_edge_routes(&registry)?,
        EdgeCommand::Uninstall { provider } => {
            let provider = provider.as_deref().map(crate::edge::EdgeProviderKind::parse_installed).transpose()?;
            Installer::production(runner).uninstall_edge_module(provider)?;
            println!("Edge provider unplugged; saved routes retained.");
        }
        EdgeCommand::Install { command: EdgeInstallCommand::Cloudflare { credentials } } => {
            Installer::production(runner).install_cloudflare_module(&credentials)?;
        }
        EdgeCommand::Install { command: EdgeInstallCommand::Nginx { tls_email } } => {
            let installer = Installer::production(runner);
            if let Some(email) = tls_email {
                // The existing auto-TLS installer installs Nginx if needed.
                installer.install_auto_tls_module(&email)?;
            } else {
                installer.install_nginx_module()?;
            }
        }
        EdgeCommand::Route { command } => match command {
            EdgeRouteCommand::List => print_edge_routes(&registry)?,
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

fn print_edge_routes(registry: &EdgeRouteRegistry) -> Result<()> {
    let routes = registry.list()?;
    if routes.is_empty() {
        println!("no edge routes configured");
    }
    for route in routes {
        println!("{:<36} {:<20} {:<6} {}", route.host, route.app, route.tls, route.upstream);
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
    name: AppName,
    command: AppCommand,
    paths: &RipuhPaths,
    registry: &AppRegistry,
    manager: &AppManager<S>,
    privileged: &PrivilegedClient<R>,
) -> Result<()> {
    match command {
        AppCommand::Config { command: None | Some(NativeConfigCommand::Show) } => print!("{}", registry.raw_text(&name)?),
        AppCommand::Config { command: Some(NativeConfigCommand::Edit) } => edit_native_config(registry, &name, true)?,
        AppCommand::Env { command: NativeEnvCommand::Edit { restart_now } } => edit_native_environment(&name, privileged, restart_now)?,
        AppCommand::Upload(args) => {
            registry.load(&name)?;
            let artifact = prepare_native_upload(&name, args)?;
            let checksum = crate::deployment::sha256_file(artifact.path())?;
            privileged.deploy_artifact(name.as_str(), artifact.name(), &checksum, artifact.path())?;
            println!("deployed {}", artifact.name().release);
        }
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

fn template(paths: &RipuhPaths, name: &AppName) -> RawAppConfig {
    RawAppConfig {
        schema: 1, name: name.to_string(), description: String::new(),
        install_root: paths.apps_root.join(name.as_str()),
        entrypoint: PathBuf::from(if paths.platform == crate::platform::HostPlatform::Windows { format!("{name}.exe") } else { name.to_string() }),
        service_user: name.service_user_name(),
        environment_file: paths.env_dir.join(format!("{name}.env")),
        keep_releases: 5, health: None,
    }
}

fn print_template(paths: &RipuhPaths, name: &AppName) -> Result<()> {
    print!("{}", toml::to_string_pretty(&template(paths, name))?);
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
        Command::App(_) | Command::Service { .. } => unreachable!("resolved before platform dispatch"),
        Command::Application { app, command } => {
            let name = AppName::parse(app)?;
            match command {
                AppCommand::Config { command: None | Some(NativeConfigCommand::Show) } => print!("{}", registry.raw_text(&name)?),
                AppCommand::Config { command: Some(NativeConfigCommand::Edit) } => return Err(unsupported("W6 remote administration parity")),
                AppCommand::Env { .. } => return Err(unsupported("W6 environment administration parity")),
                AppCommand::Upload(args) => {
                    registry.load(&name)?;
                    let artifact = prepare_native_upload(&name, args)?;
                    let checksum = crate::deployment::sha256_file(artifact.path())?;
                    crate::platform::windows::deployment::submit(&paths, &name, artifact.path(), &checksum)?;
                    println!("deployed {}", artifact.name().release);
                }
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
                    let operation = match command {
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
