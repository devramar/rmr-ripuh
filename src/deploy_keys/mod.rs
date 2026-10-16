//! Named deployment SSH identities trusted by the restricted `deploy` account.
//!
//! Private keys never live on the server. This registry stores public keys under
//! root-owned configuration and renders the single OpenSSH `AuthorizedKeysFile`.
use crate::config::RipuhPaths;
use crate::error::{io_error, Result, RipuhError};
use crate::util::atomic_file::write_atomic;
use std::fmt;
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DeployIdentityName(String);
impl DeployIdentityName {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let bytes = value.as_bytes();
        let valid = (1..=64).contains(&bytes.len())
            && bytes[0].is_ascii_alphanumeric()
            && bytes.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        if !valid { return Err(RipuhError::Validation(format!("invalid deployment identity '{value}'"))); }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str { &self.0 }
}
impl fmt::Display for DeployIdentityName { fn fmt(&self, f:&mut fmt::Formatter<'_>)->fmt::Result { f.write_str(&self.0) } }

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeployKeyRecord { pub identity: DeployIdentityName, pub key_type: String }

#[derive(Clone)]
pub struct DeployKeyRegistry { paths: RipuhPaths }
impl DeployKeyRegistry {
    pub fn new(paths: RipuhPaths) -> Self { Self { paths } }
    pub fn authorized_keys_path(&self) -> PathBuf { self.paths.ssh_dir.join("deploy_authorized_keys") }
    fn key_path(&self, identity:&DeployIdentityName)->PathBuf { self.paths.deploy_keys_dir.join(format!("{}.pub", identity.as_str())) }

    pub fn add_bytes(&self, identity:&DeployIdentityName, bytes:&[u8]) -> Result<()> {
        let key = normalize_public_key(bytes)?;
        fs::create_dir_all(&self.paths.deploy_keys_dir).map_err(|e|io_error(&self.paths.deploy_keys_dir,e))?;
        let path = self.key_path(identity);
        if path.exists() {
            let existing = fs::read(&path).map_err(|e|io_error(&path,e))?;
            if normalize_public_key(&existing)? == key { self.render()?; return Ok(()); }
            return Err(RipuhError::Validation(format!("deployment identity '{identity}' already exists with a different public key")));
        }
        write_atomic(&path, format!("{key}\n").as_bytes(), 0o644)?;
        if let Err(error)=self.render(){let _=fs::remove_file(&path);return Err(error);} Ok(())
    }

    pub fn remove(&self, identity:&DeployIdentityName)->Result<()> {
        let path=self.key_path(identity);
        let previous=fs::read(&path).map_err(|e|if e.kind()==std::io::ErrorKind::NotFound{RipuhError::Message(format!("deployment identity '{identity}' is not registered"))}else{io_error(&path,e)})?;
        fs::remove_file(&path).map_err(|e|io_error(&path,e))?;
        if let Err(error)=self.render(){let _=write_atomic(&path,&previous,0o644);let _=self.render();return Err(error);} Ok(())
    }

    pub fn list(&self)->Result<Vec<DeployKeyRecord>> {
        let mut out=Vec::new();
        let entries=match fs::read_dir(&self.paths.deploy_keys_dir){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(out),Err(e)=>return Err(io_error(&self.paths.deploy_keys_dir,e))};
        for entry in entries { let entry=entry.map_err(|e|io_error(&self.paths.deploy_keys_dir,e))?; let path=entry.path(); if path.extension().and_then(|v|v.to_str())!=Some("pub"){continue;} let stem=path.file_stem().and_then(|v|v.to_str()).ok_or_else(||RipuhError::Validation(format!("invalid deployment key filename: {}",path.display())))?; let identity=DeployIdentityName::parse(stem.to_owned())?; let key=normalize_public_key(&fs::read(&path).map_err(|e|io_error(&path,e))?)?; let key_type=key.split_whitespace().next().unwrap_or_default().to_owned(); out.push(DeployKeyRecord{identity,key_type}); }
        out.sort_by(|a,b|a.identity.cmp(&b.identity)); Ok(out)
    }

    pub fn import_file(&self, base:&DeployIdentityName, source:&std::path::Path)->Result<Vec<DeployIdentityName>> {
        let text=fs::read_to_string(source).map_err(|e|io_error(source,e))?;
        let lines:Vec<&str>=text.lines().map(str::trim).filter(|l|!l.is_empty()&&!l.starts_with('#')).collect();
        if lines.is_empty(){return Err(RipuhError::Validation("authorized-key file contains no public keys".to_owned()));}
        let mut names=Vec::new(); for (index,line) in lines.iter().enumerate(){let name=if index==0{base.clone()}else{DeployIdentityName::parse(format!("{}-{}",base.as_str(),index+1))?};self.add_bytes(&name,line.as_bytes())?;names.push(name);} Ok(names)
    }

    pub fn rendered_authorized_keys(&self)->Result<String> {
        let mut rendered=String::from("# Managed by RIPUH. Use `ripuh deploy-keys` rather than editing this file.\n");
        for record in self.list()? { let path=self.key_path(&record.identity); let key=normalize_public_key(&fs::read(&path).map_err(|e|io_error(&path,e))?)?; rendered.push_str(&format!("restrict {key}\n")); }
        Ok(rendered)
    }

    pub fn render(&self)->Result<()> {
        let rendered=self.rendered_authorized_keys()?;
        write_atomic(&self.authorized_keys_path(),rendered.as_bytes(),0o644)
    }
}

pub fn normalize_public_key(bytes:&[u8])->Result<String>{
    let text=std::str::from_utf8(bytes).map_err(|_|RipuhError::Validation("SSH public key must be UTF-8 text".to_owned()))?;
    let lines:Vec<&str>=text.lines().map(str::trim).filter(|l|!l.is_empty()&&!l.starts_with('#')).collect();
    if lines.len()!=1{return Err(RipuhError::Validation("a named deployment identity must contain exactly one public key".to_owned()));}
    let line=lines[0]; if line.chars().any(char::is_control){return Err(RipuhError::Validation("SSH public key contains control characters".to_owned()));}
    let mut fields=line.split_whitespace(); let kind=fields.next().unwrap_or_default(); let body=fields.next().unwrap_or_default();
    if !matches!(kind,"ssh-ed25519"|"ssh-rsa"|"ecdsa-sha2-nistp256"|"ecdsa-sha2-nistp384"|"ecdsa-sha2-nistp521"|"sk-ssh-ed25519@openssh.com"|"sk-ecdsa-sha2-nistp256@openssh.com") {return Err(RipuhError::Validation(format!("unsupported SSH public key type '{kind}'")));}
    if body.len()<16 || !body.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'+'|b'/'|b'=')){return Err(RipuhError::Validation("SSH public key body is malformed".to_owned()));}
    Ok(line.to_owned())
}
