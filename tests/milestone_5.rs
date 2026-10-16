use flate2::write::GzEncoder;use flate2::Compression;
use ripuh::app::{AppName,AppRegistry,RawAppConfig};use ripuh::config::RipuhPaths;use ripuh::deployment::{host_runtime,sha256_file};use ripuh::privilege::PrivilegedOperations;use ripuh::util::command::RecordingCommandRunner;
use std::fs;use std::io::Cursor;use std::path::PathBuf;
fn raw(p:&RipuhPaths)->RawAppConfig{let n=AppName::parse("test-app").unwrap();RawAppConfig{schema:1,name:"test-app".into(),description:String::new(),install_root:p.apps_root.join("test-app"),entrypoint:PathBuf::from("app"),service_user:n.service_user_name(),environment_file:p.env_dir.join("test-app.env"),keep_releases:5,health:None}}
fn make(p:&RipuhPaths,version:&str)->(std::path::PathBuf,std::path::PathBuf,std::path::PathBuf){fs::create_dir_all(&p.incoming_payloads_dir).unwrap();fs::create_dir_all(&p.incoming_ready_dir).unwrap();let base=format!("test-app_{version}_{}",host_runtime());let archive=p.incoming_payloads_dir.join(format!("{base}.tar.gz"));let f=fs::File::create(&archive).unwrap();let enc=GzEncoder::new(f,Compression::default());let mut b=tar::Builder::new(enc);let manifest=serde_json::json!({"schema":1,"application":"test-app","version":version,"createdUtc":"2026-10-16T00:00:00Z","runtime":host_runtime(),"configuration":"Release"});for(name,bytes,mode)in[("artifact.json",serde_json::to_vec(&manifest).unwrap(),0o644),("app",b"#!/bin/sh\nexit 0\n".to_vec(),0o755)]{let mut h=tar::Header::new_gnu();h.set_size(bytes.len()as u64);h.set_mode(mode);h.set_cksum();b.append_data(&mut h,name,Cursor::new(bytes)).unwrap();}let encoder=b.into_inner().unwrap();encoder.finish().unwrap();let sum=p.incoming_payloads_dir.join(format!("{base}.tar.gz.sha256"));fs::write(&sum,format!("{}  {}\n",sha256_file(&archive).unwrap(),archive.file_name().unwrap().to_string_lossy())).unwrap();let ready=p.incoming_ready_dir.join(format!("{base}.ready"));fs::write(&ready,b"").unwrap();(archive,sum,ready)}
#[test]fn ready_marker_deploys_and_drains_ingress(){let t=tempfile::tempdir().unwrap();let p=RipuhPaths::isolated(t.path());AppRegistry::new(p.clone()).register(raw(&p)).unwrap();let(a,s,r)=make(&p,"v1");let runner=RecordingCommandRunner::default();let n=PrivilegedOperations::new(&runner,p.clone()).process_updater().unwrap();assert_eq!(n,1);assert!(!a.exists()&&!s.exists()&&!r.exists());let app=AppRegistry::new(p).load(&AppName::parse("test-app").unwrap()).unwrap();assert_eq!(ripuh::deployment::ReleaseStore::current_release(&app).unwrap().unwrap().as_str(),"v1");}
#[test]fn invalid_checksum_is_quarantined(){let t=tempfile::tempdir().unwrap();let p=RipuhPaths::isolated(t.path());AppRegistry::new(p.clone()).register(raw(&p)).unwrap();let(_a,s,r)=make(&p,"v1");fs::write(&s,"0".repeat(64)).unwrap();let runner=RecordingCommandRunner::default();let _=PrivilegedOperations::new(&runner,p.clone()).process_updater();assert!(!r.exists());assert_eq!(ripuh::updater::status(&p).unwrap().quarantined,1);}
#[test]fn systemd_path_uses_ready_directory(){let p=RipuhPaths::production();let unit=ripuh::updater::systemd::render_path_unit(&p);assert!(unit.contains("DirectoryNotEmpty=/srv/ripuh/incoming/ready"));assert!(unit.contains("ripuh-updater.service"));}

#[cfg(unix)]
#[test]
fn deploy_owned_symlink_payload_is_rejected_and_quarantined(){
    use std::os::unix::fs::symlink;
    let t=tempfile::tempdir().unwrap();
    let p=RipuhPaths::isolated(t.path());
    AppRegistry::new(p.clone()).register(raw(&p)).unwrap();
    fs::create_dir_all(&p.incoming_payloads_dir).unwrap();
    fs::create_dir_all(&p.incoming_ready_dir).unwrap();
    let base=format!("test-app_v1_{}",host_runtime());
    let victim=t.path().join("victim.tar.gz");
    fs::write(&victim,b"not an artifact").unwrap();
    let archive=p.incoming_payloads_dir.join(format!("{base}.tar.gz"));
    symlink(&victim,&archive).unwrap();
    let checksum=p.incoming_payloads_dir.join(format!("{base}.tar.gz.sha256"));
    fs::write(&checksum,format!("{}\n",sha256_file(&victim).unwrap())).unwrap();
    let ready=p.incoming_ready_dir.join(format!("{base}.ready"));
    fs::write(&ready,b"").unwrap();

    let runner=RecordingCommandRunner::default();
    let processed=PrivilegedOperations::new(&runner,p.clone()).process_updater().unwrap();
    assert_eq!(processed,0);
    assert!(!ready.exists());
    assert!(!archive.exists());
    assert_eq!(ripuh::updater::status(&p).unwrap().quarantined,1);
}

#[test]
fn malformed_directory_ready_marker_is_drained_to_quarantine(){
    let t=tempfile::tempdir().unwrap();
    let p=RipuhPaths::isolated(t.path());
    fs::create_dir_all(&p.incoming_ready_dir).unwrap();
    let malformed=p.incoming_ready_dir.join("not-an-artifact.ready");
    fs::create_dir(&malformed).unwrap();
    let runner=RecordingCommandRunner::default();
    let processed=PrivilegedOperations::new(&runner,p.clone()).process_updater().unwrap();
    assert_eq!(processed,0);
    assert!(!malformed.exists());
    assert_eq!(ripuh::updater::status(&p).unwrap().quarantined,1);
}

#[test]
fn updater_refuses_recursive_processing_from_hook_context(){
    let t=tempfile::tempdir().unwrap();
    let p=RipuhPaths::isolated(t.path());
    let runner=RecordingCommandRunner::default();
    let result=PrivilegedOperations::with_hook_depth(&runner,p,1).process_updater();
    assert!(result.is_err());
}
