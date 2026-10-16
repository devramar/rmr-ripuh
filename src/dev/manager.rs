use super::model::{ssh_target,validate_ssh_user,HostProfile,HostProfileName};
use super::paths::{secure_dir,secure_file,verify_private_key_permissions,DevPaths};
use super::registry::HostRegistry;
use crate::deploy_keys::DeployIdentityName;
use crate::deployment::{ArtifactName,read_checksum_file};
use crate::error::{io_error,Result,RipuhError};
use crate::util::command::{CommandRunner,CommandSpec};
use sha2::{Digest,Sha256};
use std::fs;use std::io::Read;use std::path::{Path,PathBuf};
use uuid::Uuid;

#[derive(Clone,Debug,Default)]
pub struct AdminAccess{pub ssh_host:Option<String>,pub user:Option<String>,pub identity:Option<PathBuf>,pub port:Option<u16>}

#[derive(Clone,Debug,Default)]
pub struct RemoteModules {
    pub nginx: bool,
    pub auto_tls: bool,
    pub tls_email: Option<String>,
}

impl RemoteModules {
    fn validated(&self) -> Result<Self> {
        let mut value = self.clone();
        if value.auto_tls {
            value.nginx = true;
            let email = value.tls_email.as_deref().ok_or_else(|| RipuhError::Validation("auto TLS requires an ACME email".to_owned()))?;
            crate::edge::validate_email(email)?;
        }
        Ok(value)
    }
}
impl AdminAccess{
    fn target(&self,profile:&HostProfile)->Result<String>{if let Some(alias)=&self.ssh_host{if self.user.is_some(){return Err(RipuhError::Validation("use either --admin-user or --admin-ssh-host, not both".to_owned()));}let bytes=alias.as_bytes();let valid=(1..=255).contains(&bytes.len())&&bytes[0].is_ascii_alphanumeric()&&bytes.iter().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'));if !valid{return Err(RipuhError::Validation("invalid --admin-ssh-host".to_owned()));}return Ok(alias.clone());}let user=self.user.as_deref().ok_or_else(||RipuhError::Validation("provide --admin-user or --admin-ssh-host for this privileged operation".to_owned()))?;validate_ssh_user(user)?;Ok(ssh_target(user,&profile.host))}
    fn port_override(&self,profile:&HostProfile)->Option<u16>{if self.ssh_host.is_some(){self.port}else{Some(self.port.unwrap_or(profile.port))}}
}

pub struct RipuhDev<'a,R:CommandRunner>{runner:&'a R,paths:DevPaths,registry:HostRegistry}
impl<'a,R:CommandRunner>RipuhDev<'a,R>{
    pub fn new(runner:&'a R,paths:DevPaths)->Self{let registry=HostRegistry::new(paths.clone());Self{runner,paths,registry}}
    pub fn paths(&self)->&DevPaths{&self.paths}
    pub fn hosts(&self)->Result<Vec<HostProfile>>{self.registry.list()}
    pub fn host(&self,name:&HostProfileName)->Result<HostProfile>{self.registry.load(name)}
    pub fn add_host(&self,name:&HostProfileName,host:String,port:u16,identity:&DeployIdentityName)->Result<HostProfile>{if self.paths.host_file(name).exists(){return Err(RipuhError::Message(format!("host profile '{name}' already exists")));}let p=HostProfile::new(name,host,port,identity)?;self.registry.save(&p)?;Ok(p)}
    pub fn remove_host(&self,name:&HostProfileName,purge_keys:bool)->Result<()> {self.registry.remove(name)?;if purge_keys{let dir=self.paths.host_keys_dir(name);if dir.exists(){fs::remove_dir_all(&dir).map_err(|e|io_error(&dir,e))?;}}Ok(())}

    pub fn create_identity(&self,host:&HostProfileName,identity:&DeployIdentityName)->Result<PathBuf>{self.registry.load(host)?;self.create_identity_unchecked(host,identity)}
    fn create_identity_unchecked(&self,host:&HostProfileName,identity:&DeployIdentityName)->Result<PathBuf>{
        self.paths.ensure()?;let dir=self.paths.host_keys_dir(host);secure_dir(&dir)?;let private=self.paths.private_key(host,identity);let public=self.paths.public_key(host,identity);
        if private.exists()||public.exists(){return Err(RipuhError::Message(format!("deployment identity '{identity}' already exists locally for '{host}'")));}
        let comment=format!("ripuh:{}:{}",host.as_str(),identity.as_str());let spec=CommandSpec::new("ssh-keygen").args(["-t","ed25519","-N",""]).args(["-C",comment.as_str(),"-f"]).arg(private.as_os_str());
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;secure_file(&private)?;verify_private_key_permissions(&private)?;Ok(private)
    }
    pub fn ensure_identity(&self,host:&HostProfileName,identity:&DeployIdentityName)->Result<PathBuf>{let private=self.paths.private_key(host,identity);let public=self.paths.public_key(host,identity);if private.is_file()&&public.is_file(){verify_private_key_permissions(&private)?;return Ok(private);}if private.exists()||public.exists(){return Err(RipuhError::Validation(format!("deployment identity '{identity}' for '{host}' is incomplete; both private and public key files must exist")));}self.create_identity_unchecked(host,identity)}
    pub fn list_identities(&self,host:&HostProfileName)->Result<Vec<DeployIdentityName>>{self.registry.load(host)?;let dir=self.paths.host_keys_dir(host);let entries=match fs::read_dir(&dir){Ok(v)=>v,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>return Ok(Vec::new()),Err(e)=>return Err(io_error(&dir,e))};let mut out=Vec::new();for e in entries{let p=e.map_err(|e|io_error(&dir,e))?.path();if p.extension().and_then(|v|v.to_str())!=Some("pub"){continue;}if let Some(stem)=p.file_stem().and_then(|v|v.to_str()){out.push(DeployIdentityName::parse(stem.to_owned())?);}}out.sort();Ok(out)}
    pub fn remove_identity(&self,host:&HostProfileName,identity:&DeployIdentityName)->Result<()> {self.registry.load(host)?;let private=self.paths.private_key(host,identity);let public=self.paths.public_key(host,identity);if !private.exists()&&!public.exists(){return Err(RipuhError::Message(format!("deployment identity '{identity}' does not exist locally for '{host}'")));}if private.exists(){fs::remove_file(&private).map_err(|e|io_error(&private,e))?;}if public.exists(){fs::remove_file(&public).map_err(|e|io_error(&public,e))?;}Ok(())}

    pub fn init(&self,name:&HostProfileName,host:String,port:u16,identity:&DeployIdentityName,admin:&AdminAccess,server_package:Option<&Path>,skip_system_upgrade:bool)->Result<()> {
        self.init_with_options(name,host,port,identity,admin,server_package,skip_system_upgrade,&RemoteModules::default())
    }

    pub fn init_with_options(&self,name:&HostProfileName,host:String,port:u16,identity:&DeployIdentityName,admin:&AdminAccess,server_package:Option<&Path>,skip_system_upgrade:bool,modules:&RemoteModules)->Result<()> {
        let modules=modules.validated()?;
        let profile=if self.paths.host_file(name).exists(){let mut p=self.registry.load(name)?;if p.host!=host||p.port!=port{return Err(RipuhError::Validation(format!("existing profile '{name}' points to {}:{}",p.host,p.port)));}if p.default_identity!=identity.as_str(){p.default_identity=identity.as_str().to_owned();self.registry.save(&p)?;}p}else{self.add_host(name,host,port,identity)?};
        self.ensure_identity(name,identity)?;let package=self.resolve_server_package(server_package)?;self.bootstrap_remote(name,&profile,identity,admin,&package,skip_system_upgrade,&modules)?;self.test(name,Some(identity))?;Ok(())
    }

    pub fn authorise(&self,host:&HostProfileName,identity:Option<&DeployIdentityName>,admin:&AdminAccess)->Result<()> {let profile=self.registry.load(host)?;let identity=match identity{Some(v)=>v.clone(),None=>profile.default_identity()?};self.ensure_identity(host,&identity)?;let public=self.paths.public_key(host,&identity);let remote_tmp=format!("/tmp/ripuh-authorise.{}",Uuid::new_v4().simple());self.admin_mkdir(&profile,admin,&remote_tmp)?;let result: Result<()>=(||->Result<()>{self.admin_scp(&profile,admin,&public,&format!("{remote_tmp}/deploy.pub"))?;let cmd=format!("/usr/local/bin/ripuh deploy-keys add {} {}/deploy.pub",identity.as_str(),remote_tmp);self.admin_command(&profile,admin,&cmd,true)?;Ok(())})();let _=self.admin_command(&profile,admin,&format!("rm -rf {remote_tmp}"),false);result?;self.test(host,Some(&identity))}
    pub fn unauthorise(&self,host:&HostProfileName,identity:Option<&DeployIdentityName>,admin:&AdminAccess)->Result<()> {let profile=self.registry.load(host)?;let identity=match identity{Some(v)=>v.clone(),None=>profile.default_identity()?};let cmd=format!("/usr/local/bin/ripuh deploy-keys remove {}",identity.as_str());self.admin_command(&profile,admin,&cmd,true)}

    pub fn test(&self,host:&HostProfileName,identity:Option<&DeployIdentityName>)->Result<()> {let profile=self.registry.load(host)?;let identity=match identity{Some(v)=>v.clone(),None=>profile.default_identity()?};let key=self.paths.private_key(host,&identity);verify_private_key_permissions(&key)?;let target=ssh_target(&profile.deploy_user,&profile.host);let spec=CommandSpec::new("sftp").arg("-q").arg("-P").arg(profile.port.to_string()).arg("-i").arg(key.as_os_str()).args(["-o","BatchMode=yes","-o","IdentitiesOnly=yes","-b","-",target.as_str()]).stdin_bytes(b"pwd\nls /incoming\nquit\n".to_vec());self.runner.run(&spec)?.ensure_success(&spec)?;Ok(())}

    pub fn upload(&self,host:&HostProfileName,artifact:&Path,identity:Option<&DeployIdentityName>)->Result<ArtifactName>{let profile=self.registry.load(host)?;let identity=match identity{Some(v)=>v.clone(),None=>profile.default_identity()?};let key=self.paths.private_key(host,&identity);verify_private_key_permissions(&key)?;let artifact=artifact.canonicalize().map_err(|e|io_error(artifact,e))?;if !artifact.is_file(){return Err(RipuhError::Validation(format!("artifact is not a regular file: {}",artifact.display())));}let parsed=ArtifactName::from_archive_path(&artifact)?;let digest=sha256_file(&artifact)?;let sidecar=PathBuf::from(format!("{}.sha256",artifact.display()));if sidecar.is_file(){let expected=read_checksum_file(&sidecar)?;if expected.to_ascii_lowercase()!=digest{return Err(RipuhError::Validation(format!("checksum sidecar does not match {}",artifact.display())));}}
        let temp_checksum=std::env::temp_dir().join(format!("ripuhdev-{}.sha256",Uuid::new_v4()));let temp_ready=std::env::temp_dir().join(format!("ripuhdev-{}.ready",Uuid::new_v4()));fs::write(&temp_checksum,format!("{digest}  {}\n",artifact.file_name().unwrap().to_string_lossy())).map_err(|e|io_error(&temp_checksum,e))?;fs::write(&temp_ready,b"").map_err(|e|io_error(&temp_ready,e))?;
        let target=ssh_target(&profile.deploy_user,&profile.host);let archive_name=artifact.file_name().and_then(|v|v.to_str()).ok_or_else(||RipuhError::Validation("artifact filename is not UTF-8".to_owned()))?;let result: Result<()>=(||->Result<()>{self.deploy_scp(&profile,&key,&artifact,&format!("{target}:/incoming/payloads/{archive_name}"))?;self.deploy_scp(&profile,&key,&temp_checksum,&format!("{target}:/incoming/payloads/{archive_name}.sha256"))?;self.deploy_scp(&profile,&key,&temp_ready,&format!("{target}:/incoming/ready/{}.ready",parsed.base()))?;Ok(())})();let _=fs::remove_file(&temp_checksum);let _=fs::remove_file(&temp_ready);result?;Ok(parsed)}

    fn deploy_scp(&self,profile:&HostProfile,key:&Path,source:&Path,destination:&str)->Result<()> {let spec=CommandSpec::new("scp").arg("-P").arg(profile.port.to_string()).arg("-i").arg(key.as_os_str()).args(["-o","BatchMode=yes","-o","IdentitiesOnly=yes"]).arg(source.as_os_str()).arg(destination);self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;Ok(())}

    fn resolve_server_package(&self,explicit:Option<&Path>)->Result<PathBuf>{
        if let Some(p)=explicit{return p.canonicalize().map_err(|e|io_error(p,e));}
        let mut roots=Vec::new();
        if let Ok(cwd)=std::env::current_dir(){roots.push(cwd.join("dist"));}
        if let Ok(exe)=std::env::current_exe(){if let Some(parent)=exe.parent(){roots.push(parent.join("dist"));if let Some(grand)=parent.parent(){roots.push(grand.join("dist"));}}}
        let mut candidates=Vec::new();
        for root in roots{collect_server_packages(&root,0,&mut candidates);}
        candidates.sort();candidates.pop().ok_or_else(||RipuhError::Message("no RIPUH Linux server package found; build one with `python3 scripts/package_release.py` or pass --server-package".to_owned()))
    }

    fn bootstrap_remote(&self,host_name:&HostProfileName,profile:&HostProfile,identity:&DeployIdentityName,admin:&AdminAccess,package:&Path,skip_upgrade:bool,modules:&RemoteModules)->Result<()> {
        if !package.is_file(){return Err(RipuhError::Message(format!("server package is missing: {}",package.display())));}
        let digest=sha256_file(package)?;
        let sidecar=PathBuf::from(format!("{}.sha256",package.display()));
        if sidecar.is_file(){let expected=read_checksum_file(&sidecar)?;if expected!=digest{return Err(RipuhError::Validation(format!("server package checksum sidecar does not match {}",package.display())));}}
        let public=self.paths.public_key(host_name,identity);
        let remote_tmp=format!("/tmp/ripuh-bootstrap.{}",Uuid::new_v4().simple());
        self.admin_mkdir(profile,admin,&remote_tmp)?;
        let result: Result<()>=(||->Result<()>{
            self.admin_scp(profile,admin,package,&format!("{remote_tmp}/server.tar.gz"))?;
            self.admin_scp(profile,admin,&public,&format!("{remote_tmp}/deploy.pub"))?;
            let mut install_args=vec![format!("--deploy-identity {}",identity.as_str())];
            if skip_upgrade{install_args.push("--skip-system-upgrade".to_owned());}
            if modules.nginx{install_args.push("--nginx".to_owned());}
            if modules.auto_tls{install_args.push("--auto-tls".to_owned());let email=modules.tls_email.as_deref().expect("validated TLS email");install_args.push(format!("--email {email}"));}
            let cmd=format!("set -e; cd {remote_tmp}; printf '%s  server.tar.gz\n' '{digest}' | sha256sum -c -; mkdir package; tar -xzf server.tar.gz -C package --strip-components=1; cd package; sudo ./INSTALL --deploy-authorized-key ../deploy.pub {}",install_args.join(" "));
            self.admin_command(profile,admin,&cmd,true)?;Ok(())
        })();
        let _=self.admin_command(profile,admin,&format!("rm -rf {remote_tmp}"),false);result
    }

    fn admin_mkdir(&self,profile:&HostProfile,admin:&AdminAccess,path:&str)->Result<()> {self.admin_command(profile,admin,&format!("mkdir -m 700 {path}"),false)}
    fn admin_command(&self,profile:&HostProfile,admin:&AdminAccess,remote:&str,tty:bool)->Result<()> {let mut spec=CommandSpec::new("ssh");if tty{spec=spec.arg("-tt");}if let Some(port)=admin.port_override(profile){spec=spec.arg("-p").arg(port.to_string());}if let Some(key)=&admin.identity{spec=spec.args(["-i"]).arg(key.as_os_str());}let target=admin.target(profile)?;spec=spec.arg(target).arg(remote);self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;Ok(())}
    fn admin_scp(&self,profile:&HostProfile,admin:&AdminAccess,source:&Path,remote_path:&str)->Result<()> {let mut spec=CommandSpec::new("scp");if let Some(port)=admin.port_override(profile){spec=spec.arg("-P").arg(port.to_string());}if let Some(key)=&admin.identity{spec=spec.args(["-i"]).arg(key.as_os_str());}let target=format!("{}:{}",admin.target(profile)?,remote_path);spec=spec.arg(source.as_os_str()).arg(target);self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;Ok(())}
}

fn collect_server_packages(root:&Path,depth:u8,out:&mut Vec<PathBuf>){
    if depth>5{return;}
    let entries=match fs::read_dir(root){Ok(v)=>v,Err(_)=>return};
    for entry in entries.flatten(){let path=entry.path();if path.is_dir(){collect_server_packages(&path,depth+1,out);continue;}let name=path.file_name().and_then(|v|v.to_str()).unwrap_or_default();if name.starts_with("ripuh_")&&name.ends_with(".tar.gz"){out.push(path);}}
}

fn sha256_file(path:&Path)->Result<String>{let mut f=fs::File::open(path).map_err(|e|io_error(path,e))?;let mut h=Sha256::new();let mut b=[0u8;1024*1024];loop{let n=f.read(&mut b).map_err(|e|io_error(path,e))?;if n==0{break;}h.update(&b[..n]);}Ok(format!("{:x}",h.finalize()))}
