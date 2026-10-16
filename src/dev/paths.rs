use crate::error::{io_error,Result,RipuhError};
use super::model::HostProfileName;
use crate::deploy_keys::DeployIdentityName;
use std::fs;use std::path::{Path,PathBuf};

#[derive(Clone,Debug,Eq,PartialEq)]pub struct DevPaths{pub root:PathBuf,pub hosts_dir:PathBuf,pub keys_dir:PathBuf}
impl DevPaths{
    pub fn production()->Result<Self>{
        #[cfg(windows)] let root=std::env::var_os("APPDATA").map(PathBuf::from).ok_or_else(||RipuhError::Message("APPDATA is not set; cannot determine ripuhdev configuration directory".to_owned()))?.join("ripuh");
        #[cfg(not(windows))] let root=match std::env::var_os("XDG_CONFIG_HOME"){Some(v)=>PathBuf::from(v).join("ripuh"),None=>std::env::var_os("HOME").map(PathBuf::from).ok_or_else(||RipuhError::Message("HOME is not set; cannot determine ripuhdev configuration directory".to_owned()))?.join(".config/ripuh")};
        Ok(Self::from_root(root))
    }
    pub fn isolated(root:impl AsRef<Path>)->Self{Self::from_root(root.as_ref().to_path_buf())}
    fn from_root(root:PathBuf)->Self{Self{hosts_dir:root.join("hosts"),keys_dir:root.join("keys"),root}}
    pub fn ensure(&self)->Result<()>{secure_dir(&self.root)?;secure_dir(&self.hosts_dir)?;secure_dir(&self.keys_dir)}
    pub fn host_file(&self,name:&HostProfileName)->PathBuf{self.hosts_dir.join(format!("{}.toml",name.as_str()))}
    pub fn host_keys_dir(&self,name:&HostProfileName)->PathBuf{self.keys_dir.join(name.as_str())}
    pub fn private_key(&self,host:&HostProfileName,identity:&DeployIdentityName)->PathBuf{self.host_keys_dir(host).join(identity.as_str())}
    pub fn public_key(&self,host:&HostProfileName,identity:&DeployIdentityName)->PathBuf{self.host_keys_dir(host).join(format!("{}.pub",identity.as_str()))}
}

pub fn secure_dir(path:&Path)->Result<()>{fs::create_dir_all(path).map_err(|e|io_error(path,e))?;set_mode(path,0o700)}
pub fn secure_file(path:&Path)->Result<()>{set_mode(path,0o600)}
#[cfg(unix)]fn set_mode(path:&Path,mode:u32)->Result<()>{use std::os::unix::fs::PermissionsExt;fs::set_permissions(path,fs::Permissions::from_mode(mode)).map_err(|e|io_error(path,e))}
#[cfg(not(unix))]fn set_mode(_path:&Path,_mode:u32)->Result<()>{Ok(())}

pub fn verify_private_key_permissions(path:&Path)->Result<()> {
    if !path.is_file(){return Err(RipuhError::Message(format!("deployment private key is missing: {}",path.display())));}
    #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;let mode=fs::metadata(path).map_err(|e|io_error(path,e))?.permissions().mode()&0o777;if mode&0o077!=0{return Err(RipuhError::Validation(format!("deployment private key {} is accessible by group/other users (mode {:o}); expected 0600",path.display(),mode)));}}
    Ok(())
}
