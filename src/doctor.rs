use crate::app::{AppRegistry,SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::edge::{certbot_service, certbot_timer, module_is_installed, nginx, renewal_hook, EdgeRouteRegistry, CERTBOT_SERVICE, CERTBOT_TIMER};
use crate::error::Result;
use crate::deploy_keys::DeployKeyRegistry;
use crate::hooks::HookRegistry;
use crate::updater::{ssh,systemd};
use crate::util::command::{CommandRunner,CommandSpec};
use crate::util::executable::find_on_path;
use std::fs;

#[derive(Clone,Copy,Debug,Eq,PartialEq)]pub enum CheckLevel{Ok,Warn,Error}
#[derive(Clone,Debug)]pub struct DoctorCheck{pub level:CheckLevel,pub message:String}
#[derive(Clone,Debug)]pub struct DoctorReport{pub checks:Vec<DoctorCheck>}
impl DoctorReport{pub fn healthy(&self)->bool{!self.checks.iter().any(|c|c.level==CheckLevel::Error)}}

pub fn run_doctor<R:CommandRunner>(runner:&R,paths:&RipuhPaths)->Result<DoctorReport>{
    let mut checks=Vec::new();let os_release=fs::read_to_string("/etc/os-release").unwrap_or_default();let id=os_release.lines().find_map(|l|l.strip_prefix("ID=")).map(|v|v.trim_matches('"')).unwrap_or("unknown");
    if id=="ubuntu"{checks.push(ok("Ubuntu host detected"))}else{checks.push(warn(format!("host OS is '{id}'; RIPUH 1.0 targets Ubuntu")))}
    for command in ["systemctl","journalctl","id","sudo","sshd","runuser","timeout","apt-get","visudo","useradd","install"]{if find_on_path(command).is_some(){checks.push(ok(format!("required command '{command}' is available")))}else{checks.push(error(format!("required command '{command}' was not found on PATH")))}}

    for(path,label)in[(&paths.config_root,"configuration root"),(&paths.apps_dir,"application registry"),(&paths.hooks_dir,"hook registry"),(&paths.deploy_keys_dir,"deployment key registry"),(&paths.state_root,"state root"),(&paths.incoming_payloads_dir,"incoming payloads"),(&paths.incoming_ready_dir,"incoming ready markers"),(&paths.quarantine_dir,"quarantine")]{if path.is_dir(){checks.push(ok(format!("{label} exists: {}",path.display())))}else{checks.push(warn(format!("{label} does not exist: {}",path.display())))}}

    for user in [ssh::DEPLOY_USER,ssh::UPDATER_USER]{let spec=CommandSpec::new("id").args(["-u",user]);if runner.run(&spec).map(|o|o.is_success()).unwrap_or(false){checks.push(ok(format!("system account '{user}' exists")))}else{checks.push(warn(format!("system account '{user}' is missing")))}}

    if paths.privileged_binary.is_file(){checks.push(check_root_owned_not_writable(&paths.privileged_binary,"privileged helper"))}else{checks.push(warn(format!("privileged helper is missing: {}",paths.privileged_binary.display())))}
    if paths.operator_binary.is_file(){checks.push(ok(format!("operator binary installed: {}",paths.operator_binary.display())))}else{checks.push(warn(format!("operator binary is missing: {}",paths.operator_binary.display())))}

    let path_unit=paths.systemd_unit_dir.join(systemd::UPDATER_PATH_UNIT);let service_unit=paths.systemd_unit_dir.join(systemd::UPDATER_SERVICE_UNIT);
    check_exact_file(&mut checks,&path_unit,&systemd::render_path_unit(paths),"updater path unit");check_exact_file(&mut checks,&service_unit,&systemd::render_service_unit(paths),"updater service unit");
    let active=CommandSpec::new("systemctl").args(["is-active",systemd::UPDATER_PATH_UNIT]);if runner.run(&active).map(|o|o.is_success()).unwrap_or(false){checks.push(ok("updater path unit is active"))}else{checks.push(warn("updater path unit is not active"))}

    let ssh_expected=ssh::render_sshd_dropin(paths);check_exact_file(&mut checks,&paths.sshd_dropin_file,&ssh_expected,"deploy SSH restriction drop-in");
    if paths.sudoers_file.is_file(){checks.push(ok(format!("RIPUH sudoers policy exists: {}",paths.sudoers_file.display())))}else{checks.push(warn(format!("RIPUH sudoers policy is missing: {}",paths.sudoers_file.display())))}
    let keyfile=paths.ssh_dir.join("deploy_authorized_keys");
    let deploy_keys=DeployKeyRegistry::new(paths.clone());
    match deploy_keys.list(){
        Ok(keys) if keys.is_empty()=>checks.push(warn("deploy account has no authorised deployment identities")),
        Ok(keys)=>{
            checks.push(ok(format!("{} deployment identity key(s) registered",keys.len())));
            match (fs::read_to_string(&keyfile),deploy_keys.rendered_authorized_keys()){
                (Ok(actual),Ok(expected)) if actual==expected=>checks.push(ok("deploy authorized keys match the named registry")),
                (Ok(_),Ok(_))=>checks.push(error("deploy authorized keys differ from the named registry")),
                (Err(e),_) if e.kind()==std::io::ErrorKind::NotFound=>checks.push(error("deployment key registry exists but rendered authorized_keys is missing")),
                (Err(e),_)=>checks.push(error(format!("failed reading deploy authorized keys: {e}"))),
                (_,Err(e))=>checks.push(error(format!("failed rendering deployment key registry: {e}"))),
            }
        },
        Err(e)=>checks.push(error(format!("deployment key registry validation failed: {e}"))),
    }
    if paths.deploy_keys_dir.exists(){checks.push(check_root_owned_not_writable(&paths.deploy_keys_dir,"deployment key registry directory"));}

    let registry=AppRegistry::new(paths.clone());match registry.list(){Ok(apps)=>{checks.push(ok(format!("{} registered application(s) validated",apps.len())));let units=SystemdUnitStore::new(runner,paths.systemd_unit_dir.clone());for app in apps{match units.matches(&app){Ok(true)=>checks.push(ok(format!("{} systemd unit matches generated config",app.name))),Ok(false)=>checks.push(warn(format!("{} systemd unit is missing or differs from generated config",app.name))),Err(e)=>checks.push(error(format!("{} systemd unit check failed: {e}",app.name)))}}},Err(e)=>checks.push(error(format!("application registry validation failed: {e}")))}
    match HookRegistry::new(paths.clone()).list(){Ok(hooks)=>checks.push(ok(format!("{} trusted hook(s) validated",hooks.len()))),Err(e)=>checks.push(error(format!("hook registry validation failed: {e}")))}
    if module_is_installed(paths,"nginx") {
        if find_on_path("nginx").is_some(){checks.push(ok("optional Nginx module command is available"))}else{checks.push(error("Nginx module is registered but nginx was not found on PATH"))}
        match EdgeRouteRegistry::new(paths.clone()).list(){
            Ok(routes)=>{checks.push(ok(format!("{} Nginx edge route(s) validated",routes.len())));check_exact_file(&mut checks,&paths.nginx_config_file,&nginx::render(paths,&routes),"RIPUH Nginx configuration");}
            Err(e)=>checks.push(error(format!("edge route registry validation failed: {e}"))),
        }
        let active=CommandSpec::new("systemctl").args(["is-active","nginx"]);if runner.run(&active).map(|o|o.is_success()).unwrap_or(false){checks.push(ok("Nginx service is active"))}else{checks.push(warn("Nginx module is installed but nginx service is not active"))}
    }
    if module_is_installed(paths,"auto-tls") {
        if find_on_path("certbot").is_some(){checks.push(ok("automatic TLS Certbot command is available"))}else{checks.push(error("auto-tls module is registered but certbot was not found on PATH"))}
        check_exact_file(&mut checks,&paths.certbot_deploy_hook,&renewal_hook(),"Certbot deploy hook");
        check_exact_file(&mut checks,&paths.systemd_unit_dir.join(CERTBOT_SERVICE),&certbot_service(),"Certbot renewal service");
        check_exact_file(&mut checks,&paths.systemd_unit_dir.join(CERTBOT_TIMER),&certbot_timer(),"Certbot renewal timer");
        let active=CommandSpec::new("systemctl").args(["is-active",CERTBOT_TIMER]);if runner.run(&active).map(|o|o.is_success()).unwrap_or(false){checks.push(ok("Certbot renewal timer is active"))}else{checks.push(warn("auto-tls module is installed but renewal timer is not active"))}
    }
    let staging_count=count_entries(&paths.staging_dir);if staging_count>0{checks.push(warn(format!("{staging_count} staging item(s) remain from current/interrupted deployments")))}
    let quarantine_count=count_entries(&paths.quarantine_dir);if quarantine_count>0{checks.push(warn(format!("{quarantine_count} quarantined upload(s) require review")))}
    if std::path::Path::new("/var/run/reboot-required").exists(){checks.push(warn("Ubuntu reports that a reboot is required"))}
    Ok(DoctorReport{checks})
}

fn check_exact_file(checks:&mut Vec<DoctorCheck>,path:&std::path::Path,expected:&str,label:&str){match fs::read_to_string(path){Ok(actual) if actual==expected=>checks.push(ok(format!("{label} matches RIPUH configuration"))),Ok(_)=>checks.push(warn(format!("{label} differs from RIPUH configuration: {}",path.display()))),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>checks.push(warn(format!("{label} is missing: {}",path.display()))),Err(e)=>checks.push(error(format!("failed reading {label}: {e}")))}}
fn count_entries(path:&std::path::Path)->usize{fs::read_dir(path).map(|v|v.filter_map(|e|e.ok()).count()).unwrap_or(0)}

#[cfg(unix)]fn check_root_owned_not_writable(path:&std::path::Path,label:&str)->DoctorCheck{use std::os::unix::fs::{MetadataExt,PermissionsExt};match fs::metadata(path){Ok(m) if m.uid()==0&&m.permissions().mode()&0o022==0=>ok(format!("{label} is root-owned and not group/world-writable")),Ok(m)=>error(format!("{label} ownership/mode is unsafe (uid={}, mode={:o})",m.uid(),m.permissions().mode()&0o7777)),Err(e)=>error(format!("failed checking {label}: {e}"))}}
#[cfg(not(unix))]fn check_root_owned_not_writable(_:&std::path::Path,label:&str)->DoctorCheck{warn(format!("{label} ownership check is unavailable on this platform"))}
fn ok(m:impl Into<String>)->DoctorCheck{DoctorCheck{level:CheckLevel::Ok,message:m.into()}}fn warn(m:impl Into<String>)->DoctorCheck{DoctorCheck{level:CheckLevel::Warn,message:m.into()}}fn error(m:impl Into<String>)->DoctorCheck{DoctorCheck{level:CheckLevel::Error,message:m.into()}}
