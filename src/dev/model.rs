use crate::deploy_keys::DeployIdentityName;
use crate::error::{Result,RipuhError};
use serde::{Deserialize,Serialize};
use std::fmt;

#[derive(Clone,Debug,Eq,PartialEq,Ord,PartialOrd)]
pub struct HostProfileName(String);
impl HostProfileName{
    pub fn parse(value:impl Into<String>)->Result<Self>{let value=value.into();let b=value.as_bytes();let ok=(1..=64).contains(&b.len())&&b[0].is_ascii_alphanumeric()&&b.iter().all(|v|v.is_ascii_alphanumeric()||matches!(v,b'-'|b'_'|b'.'));if ok{Ok(Self(value))}else{Err(RipuhError::Validation(format!("invalid host profile name '{value}'")))}}
    pub fn as_str(&self)->&str{&self.0}
}
impl fmt::Display for HostProfileName{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(&self.0)}}

#[derive(Clone,Debug,Serialize,Deserialize,Eq,PartialEq)]
pub struct HostProfile{
    pub schema:u32,
    pub name:String,
    pub host:String,
    #[serde(default="default_port")]
    pub port:u16,
    #[serde(default="default_deploy_user")]
    pub deploy_user:String,
    pub default_identity:String,
}
fn default_port()->u16{22} fn default_deploy_user()->String{"deploy".to_owned()}
impl HostProfile{
    pub fn new(name:&HostProfileName,host:String,port:u16,identity:&DeployIdentityName)->Result<Self>{let p=Self{schema:1,name:name.as_str().to_owned(),host,port,deploy_user:default_deploy_user(),default_identity:identity.as_str().to_owned()};p.validate()?;Ok(p)}
    pub fn validate(&self)->Result<()> {
        HostProfileName::parse(self.name.clone())?;DeployIdentityName::parse(self.default_identity.clone())?;
        if self.schema!=1{return Err(RipuhError::Validation(format!("unsupported ripuhdev host profile schema {}",self.schema)));}
        if self.port==0{return Err(RipuhError::Validation("SSH port must be between 1 and 65535".to_owned()));}
        validate_host(&self.host)?;validate_ssh_user(&self.deploy_user)?;Ok(())
    }
    pub fn default_identity(&self)->Result<DeployIdentityName>{DeployIdentityName::parse(self.default_identity.clone())}
}

pub fn validate_host(host:&str)->Result<()> {let ok=!host.is_empty()&&host.len()<=255&&!host.chars().any(|c|c.is_whitespace()||c.is_control());if ok{Ok(())}else{Err(RipuhError::Validation(format!("invalid SSH host '{host}'")))}}
pub fn validate_ssh_user(user:&str)->Result<()> {let b=user.as_bytes();let ok=(1..=64).contains(&b.len())&&(b[0].is_ascii_alphanumeric()||b[0]==b'_')&&b.iter().all(|v|v.is_ascii_alphanumeric()||matches!(v,b'_'|b'-'|b'.'));if ok{Ok(())}else{Err(RipuhError::Validation(format!("invalid SSH user '{user}'")))}}

pub fn ssh_target(user:&str,host:&str)->String{if host.contains(':')&&!host.starts_with('['){format!("{user}@[{}]",host)}else{format!("{user}@{host}")}}
