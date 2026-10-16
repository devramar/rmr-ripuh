//! Ready-marker discovery and privileged automatic artifact processing.

use crate::app::AppName;
use crate::config::RipuhPaths;
use crate::deployment::{parse_checksum,ArtifactName};
use crate::error::{io_error,Result,RipuhError};
use crate::hooks::{HookContext,HookDispatcher};
use crate::privilege::PrivilegedOperations;
use crate::util::command::CommandRunner;
use crate::util::lock::FileLock;
use crate::util::secure_file::{open_regular_nofollow,read_text_nofollow_limited};
use serde::Serialize;
use std::fs;
use std::path::{Path,PathBuf};
use std::time::{SystemTime,UNIX_EPOCH};
use uuid::Uuid;

#[derive(Clone,Debug,Default)]
pub struct UpdaterStatus{pub ready:usize,pub payloads:usize,pub quarantined:usize}

pub fn status(paths:&RipuhPaths)->Result<UpdaterStatus>{
    Ok(UpdaterStatus{ready:count_entries(&paths.incoming_ready_dir)?,payloads:count_entries(&paths.incoming_payloads_dir)?,quarantined:count_dirs(&paths.quarantine_dir)?})
}

fn count_entries(path:&Path)->Result<usize>{let entries=match fs::read_dir(path){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(0),Err(e)=>return Err(io_error(path,e))};let mut n=0;for entry in entries{entry.map_err(RipuhError::PlainIo)?;n+=1;}Ok(n)}
fn count_dirs(path:&Path)->Result<usize>{let entries=match fs::read_dir(path){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(0),Err(e)=>return Err(io_error(path,e))};let mut n=0;for entry in entries{if entry.map_err(RipuhError::PlainIo)?.file_type().map_err(RipuhError::PlainIo)?.is_dir(){n+=1}}Ok(n)}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
struct Rejection{reason:String,application:Option<String>,detected_unix_time:u64,ready_file:String}

impl<'a,R:CommandRunner> PrivilegedOperations<'a,R>{
    pub fn process_updater(&self)->Result<usize>{
        if self.hook_depth() > 0 {
            return Err(RipuhError::Validation("the automatic updater cannot be invoked recursively from a lifecycle hook".to_owned()));
        }
        let paths=self.paths();
        let _lock=FileLock::acquire(paths.locks_dir.join("updater.lock"))?;
        fs::create_dir_all(&paths.incoming_ready_dir).map_err(|e|io_error(&paths.incoming_ready_dir,e))?;
        fs::create_dir_all(&paths.incoming_payloads_dir).map_err(|e|io_error(&paths.incoming_payloads_dir,e))?;
        fs::create_dir_all(&paths.quarantine_dir).map_err(|e|io_error(&paths.quarantine_dir,e))?;
        let mut markers=Vec::new();
        for entry in fs::read_dir(&paths.incoming_ready_dir).map_err(|e|io_error(&paths.incoming_ready_dir,e))?{
            let entry=entry.map_err(RipuhError::PlainIo)?;
            // Every directory entry is queued. Even malformed directories, symlinks, or
            // special files must be rejected and drained; otherwise DirectoryNotEmpty stays
            // true and systemd.path can continuously reactivate the updater.
            markers.push(entry.path());
        }
        markers.sort();let mut processed=0usize;
        for marker in markers{
            match self.process_ready_marker(&marker){Ok(())=>processed+=1,Err(error)=>{
                tracing::error!(marker=%marker.display(),error=%error,"automatic artifact processing failed");
                let hooks=HookDispatcher::new(self.runner(),paths.clone(),self.hook_depth());
                let _=hooks.dispatch("updater.error",&HookContext{message:Some(error.to_string()),..Default::default()},false);
                // A valid marker should always be drained. If process_ready_marker could not
                // quarantine it (for example a malformed filename), quarantine just the marker.
                if path_entry_exists(&marker){let _=quarantine_files(paths,&marker,None,None,&error.to_string(),None);}
            }}
        }
        Ok(processed)
    }

    fn process_ready_marker(&self,marker:&Path)->Result<()> {
        let paths=self.paths();
        let marker_meta=fs::symlink_metadata(marker).map_err(|e|io_error(marker,e))?;
        if !marker_meta.file_type().is_file(){return Err(RipuhError::Validation(format!("ready marker is not a regular file: {}",marker.display())));}
        if marker_meta.len() > 1024 {return Err(RipuhError::Validation(format!("ready marker exceeds 1024 byte limit: {}",marker.display())));}
        let filename=marker.file_name().and_then(|s|s.to_str()).ok_or_else(||RipuhError::Validation("ready-marker filename must be UTF-8".to_owned()))?;
        let base=filename.strip_suffix(".ready").ok_or_else(||RipuhError::Validation(format!("ready marker must end in .ready: {filename}")))?;
        let artifact=ArtifactName::parse_base(base)?;
        let archive=paths.incoming_payloads_dir.join(artifact.archive_filename());
        let checksum_path=paths.incoming_payloads_dir.join(artifact.checksum_filename());
        let hooks=HookDispatcher::new(self.runner(),paths.clone(),self.hook_depth());
        let ctx=HookContext{app:Some(artifact.app.clone()),release:Some(artifact.release.to_string()),artifact:Some(archive.display().to_string()),..Default::default()};
        let _=hooks.dispatch("artifact.received",&ctx,false);

        let result=(||->Result<()>{
            // Both payload files live in a directory writable by the deploy account. Open the
            // exact final path component with O_NOFOLLOW and validate the opened descriptor,
            // rather than trusting metadata checks that can be raced or symlinked.
            let checksum_text=read_text_nofollow_limited(&checksum_path,8*1024)?;
            let checksum=parse_checksum(&checksum_text)?;
            let mut source=open_regular_nofollow(&archive)?;
            // Feed the already-open deploy-owned source through the same bounded root-owned
            // staging copy used by manual deployment. Inspection and extraction both consume
            // that stable copy, closing the ingress TOCTOU window.
            self.deploy_from_reader(&artifact.app,&artifact,&checksum,&mut source)
        })();
        match result{
            Ok(())=>{remove_if_exists(marker)?;remove_if_exists(&archive)?;remove_if_exists(&checksum_path)?;Ok(())}
            Err(error)=>{
                let _=hooks.dispatch("artifact.rejected",&HookContext{message:Some(error.to_string()),..ctx.clone()},false);
                quarantine_files(paths,marker,Some(&archive),Some(&checksum_path),&error.to_string(),Some(&artifact.app))?;
                Err(error)
            }
        }
    }
}

fn quarantine_files(paths:&RipuhPaths,marker:&Path,archive:Option<&Path>,checksum:Option<&Path>,reason:&str,app:Option<&AppName>)->Result<PathBuf>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let dir=paths.quarantine_dir.join(format!("{now}-{}",Uuid::new_v4()));fs::create_dir_all(&dir).map_err(|e|io_error(&dir,e))?;
    for source in [Some(marker),archive,checksum].into_iter().flatten(){if path_entry_exists(source){let target=dir.join(source.file_name().ok_or_else(||RipuhError::Validation("quarantine source has no filename".to_owned()))?);fs::rename(source,&target).map_err(|e|io_error(source,e))?;}}
    let rejection=Rejection{reason:reason.to_owned(),application:app.map(ToString::to_string),detected_unix_time:now,ready_file:marker.file_name().and_then(|s|s.to_str()).unwrap_or("unknown").to_owned()};
    let bytes=serde_json::to_vec_pretty(&rejection).map_err(|e|RipuhError::Message(format!("failed to serialize rejection: {e}")))?;crate::util::atomic_file::write_atomic(&dir.join("rejection.json"),&bytes,0o644)?;Ok(dir)
}

fn remove_if_exists(path:&Path)->Result<()>{match fs::remove_file(path){Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(e)=>Err(io_error(path,e))}}

fn path_entry_exists(path:&Path)->bool{fs::symlink_metadata(path).is_ok()}
