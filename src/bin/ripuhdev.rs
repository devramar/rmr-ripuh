use clap::{Args, Parser, Subcommand};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfileName, RemoteModules, RipuhDev};
use ripuh::edge::validate_email;
use ripuh::util::command::ProcessCommandRunner;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

#[derive(Parser,Debug)]
#[command(name="ripuhdev",about="RIPUH workstation host and deployment client",version=ripuh::VERSION)]
struct Cli { #[command(subcommand)] command: Command }
#[derive(Subcommand,Debug)]
enum Command {
    /// Bootstrap an Ubuntu VM and establish this workstation's restricted deploy identity.
    Init(InitArgs),
    /// List configured RIPUH host profiles.
    Hosts,
    /// Manage local host profiles.
    Host { #[command(subcommand)] command: HostCommand },
    /// Manage local per-host deployment keypairs.
    Identity { #[command(subcommand)] command: IdentityCommand },
    /// Authorise a local deployment identity on an existing RIPUH host using one-time admin SSH access.
    Authorise(RemoteIdentityArgs),
    /// Revoke a deployment identity on a RIPUH host using one-time admin SSH access.
    Unauthorise(RemoteIdentityArgs),
    /// Verify the restricted SFTP deployment connection.
    Test(HostIdentityArgs),
    /// Upload an application artifact, checksum, then ready marker.
    Upload(UploadArgs),
}
#[derive(Args,Debug)]
struct InitArgs {
    profile:String,
    #[arg(long)]host:String,
    #[arg(long,default_value_t=22)]port:u16,
    #[arg(long)]identity:String,
    #[command(flatten)]admin:AdminArgs,
    #[arg(long)]server_package:Option<PathBuf>,
    #[arg(long)]skip_system_upgrade:bool,
    /// Install RIPUH's optional Nginx edge module.
    #[arg(long)]nginx:bool,
    /// Install RIPUH automatic TLS management. Implies --nginx.
    #[arg(long)]auto_tls:bool,
    /// ACME account email used by Certbot.
    #[arg(long,alias="email")]tls_email:Option<String>,
    /// Never prompt for optional modules; unspecified options default to off.
    #[arg(long)]non_interactive:bool,
}
#[derive(Args,Debug,Clone,Default)]
struct AdminArgs {
    /// Existing privileged SSH username. Not persisted.
    #[arg(long)]admin_user:Option<String>,
    /// Existing privileged SSH private key. Not persisted.
    #[arg(long)]admin_identity:Option<PathBuf>,
    /// SSH config alias to use instead of --admin-user. Not persisted.
    #[arg(long)]admin_ssh_host:Option<String>,
    /// Override the admin SSH port only.
    #[arg(long)]admin_port:Option<u16>,
}
impl AdminArgs { fn access(self)->AdminAccess { AdminAccess{ssh_host:self.admin_ssh_host,user:self.admin_user,identity:self.admin_identity,port:self.admin_port} } }
#[derive(Subcommand,Debug)] enum HostCommand { Add{profile:String,#[arg(long)]host:String,#[arg(long,default_value_t=22)]port:u16,#[arg(long)]identity:String}, Show{profile:String}, Remove{profile:String,#[arg(long)]purge_keys:bool} }
#[derive(Subcommand,Debug)] enum IdentityCommand { List{profile:String}, Create{profile:String,#[arg(long)]identity:Option<String>}, Remove{profile:String,#[arg(long)]identity:Option<String>} }
#[derive(Args,Debug)] struct RemoteIdentityArgs { profile:String,#[arg(long)]identity:Option<String>,#[command(flatten)]admin:AdminArgs }
#[derive(Args,Debug)] struct HostIdentityArgs { profile:String,#[arg(long)]identity:Option<String> }
#[derive(Args,Debug)] struct UploadArgs { profile:String,artifact:PathBuf,#[arg(long)]identity:Option<String> }

fn main(){tracing_subscriber::fmt().with_target(false).with_max_level(tracing::Level::WARN).init();if let Err(e)=run(){eprintln!("error: {e}");std::process::exit(1)}}
fn run()->ripuh::Result<()> {
    let cli=Cli::parse();let runner=ProcessCommandRunner;let dev=RipuhDev::new(&runner,DevPaths::production()?);
    match cli.command {
        Command::Init(a)=>{
            let profile=HostProfileName::parse(a.profile)?;let identity=DeployIdentityName::parse(a.identity)?;
            let modules=resolve_modules(a.nginx,a.auto_tls,a.tls_email,a.non_interactive)?;
            println!("initialising {profile} for deployment identity {identity}");
            if modules.nginx{println!("optional module: nginx");}
            if modules.auto_tls{println!("optional module: auto-tls");}
            dev.init_with_options(&profile,a.host,a.port,&identity,&a.admin.access(),a.server_package.as_deref(),a.skip_system_upgrade,&modules)?;
            println!("{profile}: RIPUH host ready");
        }
        Command::Hosts=>{let hosts=dev.hosts()?;if hosts.is_empty(){println!("no RIPUH host profiles configured");}for h in hosts{println!("{:<24} {:<32} identity={}",h.name,format!("{}:{}",h.host,h.port),h.default_identity);}}
        Command::Host{command}=>match command{
            HostCommand::Add{profile,host,port,identity}=>{let name=HostProfileName::parse(profile)?;let identity=DeployIdentityName::parse(identity)?;let p=dev.add_host(&name,host,port,&identity)?;println!("added {} -> {}:{}",p.name,p.host,p.port);}
            HostCommand::Show{profile}=>{let p=dev.host(&HostProfileName::parse(profile)?)?;println!("Profile:          {}",p.name);println!("Host:             {}:{}",p.host,p.port);println!("Deploy user:      {}",p.deploy_user);println!("Default identity: {}",p.default_identity);}
            HostCommand::Remove{profile,purge_keys}=>{let name=HostProfileName::parse(profile)?;dev.remove_host(&name,purge_keys)?;println!("removed host profile {name}{}",if purge_keys{" and local keys"}else{""});}
        },
        Command::Identity{command}=>match command{
            IdentityCommand::List{profile}=>{let host=HostProfileName::parse(profile)?;let ids=dev.list_identities(&host)?;if ids.is_empty(){println!("no local identities for {host}");}for id in ids{println!("{id}");}}
            IdentityCommand::Create{profile,identity}=>{let host=HostProfileName::parse(profile)?;let p=dev.host(&host)?;let id=identity.map(DeployIdentityName::parse).transpose()?.unwrap_or(p.default_identity()?);let path=dev.create_identity(&host,&id)?;println!("created {id} at {}",path.display());}
            IdentityCommand::Remove{profile,identity}=>{let host=HostProfileName::parse(profile)?;let p=dev.host(&host)?;let id=identity.map(DeployIdentityName::parse).transpose()?.unwrap_or(p.default_identity()?);dev.remove_identity(&host,&id)?;println!("removed local identity {id}; remote authorisation is unchanged");}
        },
        Command::Authorise(a)=>{let host=HostProfileName::parse(a.profile)?;let id=a.identity.map(DeployIdentityName::parse).transpose()?;dev.authorise(&host,id.as_ref(),&a.admin.access())?;println!("{host}: deployment identity authorised");}
        Command::Unauthorise(a)=>{let host=HostProfileName::parse(a.profile)?;let id=a.identity.map(DeployIdentityName::parse).transpose()?;dev.unauthorise(&host,id.as_ref(),&a.admin.access())?;println!("{host}: deployment identity revoked remotely; local key retained");}
        Command::Test(a)=>{let host=HostProfileName::parse(a.profile)?;let id=a.identity.map(DeployIdentityName::parse).transpose()?;dev.test(&host,id.as_ref())?;println!("{host}: restricted deployment connection OK");}
        Command::Upload(a)=>{let host=HostProfileName::parse(a.profile)?;let id=a.identity.map(DeployIdentityName::parse).transpose()?;let artifact=dev.upload(&host,&a.artifact,id.as_ref())?;println!("{host}: uploaded {} and activated {}.ready",a.artifact.display(),artifact.base());}
    } Ok(())
}

fn resolve_modules(mut nginx:bool, mut auto_tls:bool, mut email:Option<String>, non_interactive:bool)->ripuh::Result<RemoteModules> {
    if auto_tls { nginx=true; }
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal() && !non_interactive;
    if interactive && !nginx && !auto_tls {
        nginx = prompt_yes_no("Install RIPUH-managed Nginx edge routing?", false)?;
    }
    if interactive && nginx && !auto_tls {
        auto_tls = prompt_yes_no("Install RIPUH automatic TLS management (Certbot)?", false)?;
    }
    if auto_tls {
        nginx=true;
        if email.is_none() && interactive { email=Some(prompt_line("ACME account email")?); }
        let value=email.as_deref().ok_or_else(||ripuh::RipuhError::Validation("--auto-tls requires --tls-email in non-interactive mode".to_owned()))?;
        validate_email(value)?;
    }
    Ok(RemoteModules{nginx,auto_tls,tls_email:email})
}

fn prompt_yes_no(label:&str,default:bool)->ripuh::Result<bool>{
    let suffix=if default{"[Y/n]"}else{"[y/N]"};print!("{label} {suffix} ");io::stdout().flush()?;let mut line=String::new();io::stdin().read_line(&mut line)?;let value=line.trim().to_ascii_lowercase();if value.is_empty(){return Ok(default);}match value.as_str(){"y"|"yes"=>Ok(true),"n"|"no"=>Ok(false),_=>Err(ripuh::RipuhError::Validation("expected yes or no".to_owned()))}
}
fn prompt_line(label:&str)->ripuh::Result<String>{print!("{label}: ");io::stdout().flush()?;let mut line=String::new();io::stdin().read_line(&mut line)?;let value=line.trim().to_owned();if value.is_empty(){Err(ripuh::RipuhError::Validation(format!("{label} cannot be empty")))}else{Ok(value)}}
