use flate2::write::GzEncoder;
use flate2::Compression;
use ripuh::app::{AppName, AppRegistry, HealthConfig, RawAppConfig};
use ripuh::config::RipuhPaths;
use ripuh::deployment::{ArtifactName, DeploymentEngine, HealthChecker, HealthResult, NoopDeploymentEvents, ReleaseStore, sha256_file};
use ripuh::platform::{LogOptions, ServiceManager, ServiceStatus};
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn raw(paths: &RipuhPaths) -> RawAppConfig {
    let app = AppName::parse("test-app").unwrap();
    RawAppConfig { schema:1, name:"test-app".into(), description:String::new(), install_root:paths.apps_root.join("test-app"), entrypoint:PathBuf::from("app"), service_user:app.service_user_name(), environment_file:paths.env_dir.join("test-app.env"), keep_releases:5, health:Some(HealthConfig { kind:"http".into(), url:"http://127.0.0.1:12345/health".into(), timeout_seconds:1, attempts:1, delay_seconds:0 }) }
}

#[derive(Default)]
struct Services { actions: Mutex<Vec<&'static str>> }
impl ServiceManager for Services {
    fn status(&self,_:&ripuh::app::AppConfig)->ripuh::Result<ServiceStatus>{Ok(ServiceStatus{active_state:"active".into(),sub_state:"running".into(),unit_file_state:"enabled".into(),main_pid:Some(1)})}
    fn start(&self,_:&ripuh::app::AppConfig)->ripuh::Result<()>{Ok(())}
    fn stop(&self,_:&ripuh::app::AppConfig)->ripuh::Result<()>{self.actions.lock().unwrap().push("stop");Ok(())}
    fn restart(&self,_:&ripuh::app::AppConfig)->ripuh::Result<()>{self.actions.lock().unwrap().push("restart");Ok(())}
    fn enable(&self,_:&ripuh::app::AppConfig)->ripuh::Result<()>{Ok(())}
    fn disable(&self,_:&ripuh::app::AppConfig)->ripuh::Result<()>{Ok(())}
    fn logs(&self,_:&ripuh::app::AppConfig,_:&LogOptions)->ripuh::Result<()>{Ok(())}
}

struct SequencedHealth(Mutex<VecDeque<bool>>);
impl SequencedHealth { fn new(values: impl IntoIterator<Item=bool>) -> Self { Self(Mutex::new(values.into_iter().collect())) } }
impl HealthChecker for SequencedHealth {
    fn check(&self,_:&ripuh::app::AppConfig)->ripuh::Result<HealthResult>{ let v=self.0.lock().unwrap().pop_front().unwrap_or(true); Ok(HealthResult{healthy:v,message:if v{"ok"}else{"broken"}.into()}) }
}

fn artifact(path:&Path, version:&str){
    let file=fs::File::create(path).unwrap(); let enc=GzEncoder::new(file,Compression::default()); let mut b=tar::Builder::new(enc);
    let manifest=serde_json::json!({"schema":1,"application":"test-app","version":version,"createdUtc":"2026-10-16T00:00:00Z","runtime":ripuh::deployment::host_runtime(),"configuration":"Release"});
    for (name,bytes,mode) in [("artifact.json",serde_json::to_vec(&manifest).unwrap(),0o644),("app",b"#!/bin/sh\nexit 0\n".to_vec(),0o755)] {
        let mut h=tar::Header::new_gnu(); h.set_size(bytes.len() as u64); h.set_mode(mode); h.set_cksum(); b.append_data(&mut h,name,Cursor::new(bytes)).unwrap();
    }
    b.finish().unwrap();
}

#[test]
fn broken_release_rolls_back_to_previous_healthy_release(){
    let temp=tempfile::tempdir().unwrap(); let paths=RipuhPaths::isolated(temp.path()); let registry=AppRegistry::new(paths.clone()); registry.register(raw(&paths)).unwrap();
    let runtime=ripuh::deployment::host_runtime();
    let first=temp.path().join(format!("test-app_v1_{runtime}.tar.gz")); artifact(&first,"v1"); let first_name=ArtifactName::from_archive_path(&first).unwrap();
    let second=temp.path().join(format!("test-app_v2_{runtime}.tar.gz")); artifact(&second,"v2"); let second_name=ArtifactName::from_archive_path(&second).unwrap();
    let services=Services::default(); let health=SequencedHealth::new([true,false,true]); let events=NoopDeploymentEvents;
    let engine=DeploymentEngine::new(paths.clone(),&services,&health,&events);
    engine.deploy(&first_name.app,&first_name,&first,&sha256_file(&first).unwrap()).unwrap();
    assert!(engine.deploy(&second_name.app,&second_name,&second,&sha256_file(&second).unwrap()).is_err());
    let config=registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert_eq!(ReleaseStore::current_release(&config).unwrap().unwrap().as_str(),"v1");
    assert_eq!(services.actions.lock().unwrap().as_slice(), &["restart","restart","restart"]);
    let state=ripuh::deployment::AppStateStore::new(paths).load(&config.name).unwrap();
    assert_eq!(state.last_deployment_status.as_deref(),Some("rolled_back")); assert!(!state.degraded);
}

#[test]
fn failed_manual_rollback_restores_previous_current_release(){
    let temp=tempfile::tempdir().unwrap(); let paths=RipuhPaths::isolated(temp.path()); let registry=AppRegistry::new(paths.clone()); registry.register(raw(&paths)).unwrap();
    let runtime=ripuh::deployment::host_runtime();
    let first=temp.path().join(format!("test-app_v1_{runtime}.tar.gz")); artifact(&first,"v1"); let first_name=ArtifactName::from_archive_path(&first).unwrap();
    let second=temp.path().join(format!("test-app_v2_{runtime}.tar.gz")); artifact(&second,"v2"); let second_name=ArtifactName::from_archive_path(&second).unwrap();
    // v1 deploy, v2 deploy, manual rollback target health fails, restored v2 is healthy.
    let services=Services::default(); let health=SequencedHealth::new([true,true,false,true]); let events=NoopDeploymentEvents;
    let engine=DeploymentEngine::new(paths.clone(),&services,&health,&events);
    engine.deploy(&first_name.app,&first_name,&first,&sha256_file(&first).unwrap()).unwrap();
    engine.deploy(&second_name.app,&second_name,&second,&sha256_file(&second).unwrap()).unwrap();
    let v1=ripuh::deployment::ReleaseId::parse("v1").unwrap();
    assert!(engine.rollback(&first_name.app,Some(&v1)).is_err());
    let config=registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert_eq!(ReleaseStore::current_release(&config).unwrap().unwrap().as_str(),"v2");
    let state=ripuh::deployment::AppStateStore::new(paths).load(&config.name).unwrap();
    assert_eq!(state.last_deployment_status.as_deref(),Some("manual_rollback_reverted"));
    assert!(!state.degraded);
    assert_eq!(services.actions.lock().unwrap().as_slice(), &["restart","restart","restart","restart"]);
}

#[test]
fn broken_first_release_is_stopped_deactivated_and_marked_degraded(){
    let temp=tempfile::tempdir().unwrap(); let paths=RipuhPaths::isolated(temp.path()); let registry=AppRegistry::new(paths.clone()); registry.register(raw(&paths)).unwrap();
    let runtime=ripuh::deployment::host_runtime();
    let first=temp.path().join(format!("test-app_v1_{runtime}.tar.gz")); artifact(&first,"v1"); let first_name=ArtifactName::from_archive_path(&first).unwrap();
    let services=Services::default(); let health=SequencedHealth::new([false]); let events=NoopDeploymentEvents;
    let engine=DeploymentEngine::new(paths.clone(),&services,&health,&events);
    assert!(engine.deploy(&first_name.app,&first_name,&first,&sha256_file(&first).unwrap()).is_err());
    let config=registry.load(&AppName::parse("test-app").unwrap()).unwrap();
    assert!(ReleaseStore::current_release(&config).unwrap().is_none());
    let state=ripuh::deployment::AppStateStore::new(paths).load(&config.name).unwrap();
    assert_eq!(state.last_deployment_status.as_deref(),Some("rollback_failed"));
    assert!(state.degraded);
    assert_eq!(services.actions.lock().unwrap().as_slice(), &["restart","stop"]);
}
