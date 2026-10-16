use clap::{Parser, Subcommand};
use ripuh::app::{AppName, RawAppConfig};
use ripuh::deployment::{ArtifactName, ReleaseId};
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::edge::{EdgeHost, RawEdgeRoute};
use ripuh::hooks::HookId;
use ripuh::privilege::{ensure_running_as_root, PrivilegedOperations};
use ripuh::util::command::ProcessCommandRunner;
use std::io::Read;

#[derive(Parser, Debug)]
#[command(name="ripuh-priv",about="RIPUH constrained privileged helper",version=ripuh::VERSION)]
struct Cli { #[command(subcommand)] command: Command }

#[derive(Subcommand, Debug)]
enum Command {
    Service { #[command(subcommand)] command: ServiceCommand },
    App { #[command(subcommand)] command: AppCommand },
    Deployment { #[command(subcommand)] command: DeploymentCommand },
    Updater { #[command(subcommand)] command: UpdaterCommand },
    Hook { #[command(subcommand)] command: HookCommand },
    DeployKey { #[command(subcommand)] command: DeployKeyCommand },
    Edge { #[command(subcommand)] command: EdgeCommand },
}
#[derive(Subcommand,Debug)] enum ServiceCommand { Start{app:String}, Stop{app:String}, Restart{app:String}, Enable{app:String}, Disable{app:String} }
#[derive(Subcommand,Debug)] enum AppCommand { Install, Remove{app:String} }
#[derive(Subcommand,Debug)] enum DeploymentCommand { Deploy{app:String,artifact:String,checksum:String}, Rollback{app:String,release:Option<String>}, Prune{app:String} }
#[derive(Subcommand,Debug)] enum UpdaterCommand { Process, Status }
#[derive(Subcommand,Debug)] enum DeployKeyCommand { Add{identity:String}, Remove{identity:String} }
#[derive(Subcommand,Debug)] enum HookCommand {
    Add{event:String,#[arg(long)]app:Option<String>,#[arg(long,default_value_t=0)]order:i32,#[arg(long,default_value_t=30)]timeout:u32},
    Remove{id:String}, Enable{id:String}, Disable{id:String}, Test{id:String},
}
#[derive(Subcommand,Debug)] enum EdgeCommand { Route{#[command(subcommand)]command:EdgeRouteCommand}, Test, Reload, Tls{#[command(subcommand)]command:EdgeTlsCommand} }
#[derive(Subcommand,Debug)] enum EdgeRouteCommand { Put{#[arg(long)]replace:bool}, Remove{host:String} }
#[derive(Subcommand,Debug)] enum EdgeTlsCommand { Issue{host:String}, Renew{#[arg(long)]dry_run:bool} }

fn main() {
    tracing_subscriber::fmt().with_target(false).with_max_level(tracing::Level::WARN).init();
    if let Err(e)=run(){eprintln!("error: {e}");std::process::exit(1)}
}

fn run()->ripuh::Result<()> {
    let cli=Cli::parse();
    let runner=ProcessCommandRunner;
    ensure_running_as_root(&runner)?;
    let hook_depth=std::env::var("RIPUH_HOOK_DEPTH").ok().and_then(|v|v.parse::<u32>().ok()).unwrap_or(0).min(32);
    let operations=PrivilegedOperations::production(&runner,hook_depth);
    match cli.command {
        Command::Service{command}=>{let(action,app)=match command{ServiceCommand::Start{app}=>("start",app),ServiceCommand::Stop{app}=>("stop",app),ServiceCommand::Restart{app}=>("restart",app),ServiceCommand::Enable{app}=>("enable",app),ServiceCommand::Disable{app}=>("disable",app)};operations.service_action(&AppName::parse(app)?,action)}
        Command::App{command}=>match command{AppCommand::Install=>{let mut input=String::new();std::io::stdin().read_to_string(&mut input)?;operations.install_app(toml::from_str::<RawAppConfig>(&input)?)},AppCommand::Remove{app}=>operations.remove_app(&AppName::parse(app)?)},
        Command::Deployment{command}=>match command{DeploymentCommand::Deploy{app,artifact,checksum}=>{let app=AppName::parse(app)?;let artifact=ArtifactName::parse_base(&artifact)?;operations.deploy_from_reader(&app,&artifact,&checksum,&mut std::io::stdin())},DeploymentCommand::Rollback{app,release}=>{let app=AppName::parse(app)?;let release=release.map(ReleaseId::parse).transpose()?;println!("{}",operations.rollback(&app,release.as_ref())?);Ok(())},DeploymentCommand::Prune{app}=>{for release in operations.prune(&AppName::parse(app)?)?{println!("{release}");}Ok(())}},
        Command::Hook{command}=>match command{HookCommand::Add{event,app,order,timeout}=>{let mut bytes=Vec::new();std::io::stdin().read_to_end(&mut bytes)?;let app=app.map(AppName::parse).transpose()?;println!("{}",operations.hook_add(event,app,order,timeout,&bytes)?);Ok(())},HookCommand::Remove{id}=>operations.hook_remove(&HookId::parse(id)?),HookCommand::Enable{id}=>operations.hook_set_enabled(&HookId::parse(id)?,true),HookCommand::Disable{id}=>operations.hook_set_enabled(&HookId::parse(id)?,false),HookCommand::Test{id}=>operations.hook_test(&HookId::parse(id)?)},
        Command::Updater{command}=>match command{UpdaterCommand::Process=>{let count=operations.process_updater()?;println!("processed {count} artifact(s)");Ok(())},UpdaterCommand::Status=>{let status=operations.updater_status()?;println!("Ready:       {}",status.ready);println!("Payloads:    {}",status.payloads);println!("Quarantined: {}",status.quarantined);Ok(())}},
        Command::DeployKey{command}=>match command{DeployKeyCommand::Add{identity}=>{let identity=DeployIdentityName::parse(identity)?;let mut key=Vec::new();std::io::stdin().read_to_end(&mut key)?;operations.deploy_key_add(&identity,&key)},DeployKeyCommand::Remove{identity}=>operations.deploy_key_remove(&DeployIdentityName::parse(identity)?)},
        Command::Edge{command}=>match command {
            EdgeCommand::Route{command}=>match command {
                EdgeRouteCommand::Put{replace}=>{let mut input=String::new();std::io::stdin().read_to_string(&mut input)?;let route=operations.edge_put(toml::from_str::<RawEdgeRoute>(&input)?,replace)?;println!("{} -> {}",route.host,route.upstream);Ok(())},
                EdgeRouteCommand::Remove{host}=>operations.edge_remove(&EdgeHost::parse(host)?),
            },
            EdgeCommand::Test=>operations.edge_test(),
            EdgeCommand::Reload=>operations.edge_reload(),
            EdgeCommand::Tls{command}=>match command { EdgeTlsCommand::Issue{host}=>operations.edge_tls_issue(&EdgeHost::parse(host)?), EdgeTlsCommand::Renew{dry_run}=>operations.edge_tls_renew(dry_run) },
        },
    }
}
