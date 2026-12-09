//! W3 persistent control plane. SCM owns lifetime; the pipe grants access only to local
//! administrators and SYSTEM. No impersonation, shell dispatch, caller-selected SCM identity,
//! or fallback to direct elevated mutations on pipe failure.
use super::{
    administration,
    host::report,
    pipe,
    protocol::{self, Operation, Request, Response},
    scm::{WindowsServiceManager, await_state, scm_error, stop_service},
};
use crate::app::{AppManager, AppName, AppRegistry};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError};
use crate::util::{command::ProcessCommandRunner, lock::FileLock};
use std::ffi::{OsStr, OsString};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use windows_service::service::{
    Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceErrorControl,
    ServiceFailureActions, ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState,
    ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

pub const SERVICE: &str = "Ripuh.Host";
define_windows_service!(broker_main, run_service_main);

pub fn run() -> Result<()> {
    service_dispatcher::start(SERVICE, broker_main).map_err(scm_error)
}

fn run_service_main(_args: Vec<OsString>) {
    if let Err(error) = serve() {
        eprintln!("RIPUH broker: {error}");
    }
}

fn serve() -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&stop);
    let handle = service_control_handler::register(SERVICE, move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            signal.store(true, Ordering::Release);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })
    .map_err(scm_error)?;
    report(&handle, ServiceState::StartPending, 0)?;
    let result = (|| -> Result<()> {
        let paths = RipuhPaths::production();
        let mut server = pipe::Server::create()?;
        report(&handle, ServiceState::Running, 0)?;
        while server.accept(&stop)? {
            if let Err(error) = server.serve_one(&stop, |frame| {
                let result =
                    Request::decode(frame).and_then(|request| dispatch(&paths, request.operation));
                protocol::encode(&Response::from_result(result))
            }) {
                // Malformed/disconnected clients do not take the service down.
                eprintln!("RIPUH broker transport: {error}");
            }
        }
        report(&handle, ServiceState::StopPending, 0)?;
        Ok(())
    })();
    report(
        &handle,
        ServiceState::Stopped,
        if result.is_ok() { 0 } else { 1067 },
    )?;
    result
}

fn dispatch(paths: &RipuhPaths, operation: Operation) -> Result<()> {
    let runner = ProcessCommandRunner;
    // The fixed production paths are never supplied by the pipe client. W4 verifies
    // release-root ACLs before deployment; reject reparse points at the registry boundary.
    for root in [
        &paths.program_root,
        &paths.apps_root,
        &paths.apps_dir,
        &paths.env_dir,
        &paths.locks_dir,
    ] {
        administration::ordinary_path(root)?;
    }
    match operation {
        Operation::Ping => Ok(()),
        Operation::Register(raw) => administration::register(&runner, paths, *raw),
        Operation::Remove(name) => administration::remove(&runner, paths, &AppName::parse(name)?),
        Operation::Start(name) => {
            lifecycle(paths, &name, false, |manager, name| manager.start(name))
        }
        Operation::Stop(name) => lifecycle(paths, &name, true, |manager, name| manager.stop(name)),
        Operation::Restart(name) => {
            lifecycle(paths, &name, true, |manager, name| manager.restart(name))
        }
        Operation::Deploy {
            app,
            artifact,
            checksum,
            ticket,
        } => super::deployment::deploy(paths, &AppName::parse(app)?, &artifact, &checksum, ticket),
        Operation::Rollback { app, release } => {
            let release = release
                .map(crate::deployment::ReleaseId::parse)
                .transpose()?;
            super::deployment::rollback(paths, &AppName::parse(app)?, release.as_ref())
        }
        Operation::SetVersion {
            app,
            release,
            restart_now,
        } => super::deployment::set_version(
            paths,
            &AppName::parse(app)?,
            &crate::deployment::ReleaseId::parse(release)?,
            restart_now,
        ),
        Operation::Prune(name) => super::deployment::prune(paths, &AppName::parse(name)?),
    }
}

fn lifecycle(
    paths: &RipuhPaths,
    name: &str,
    clear_pins: bool,
    action: impl FnOnce(&AppManager<WindowsServiceManager>, &AppName) -> Result<()>,
) -> Result<()> {
    let name = AppName::parse(name)?;
    let _lock = FileLock::acquire(paths.locks_dir.join("windows-apps.lock"))?;
    let registry = AppRegistry::new(paths.clone());
    administration::ordinary_path(&registry.config_path(&name))?;
    let _app_lock = FileLock::acquire(paths.locks_dir.join(format!("app-{name}.lock")))?;
    let app = registry.load(&name)?;
    action(
        &AppManager::new(registry, WindowsServiceManager::new(paths)),
        &name,
    )?;
    if clear_pins {
        crate::deployment::selection::SelectionPins::clear(&app)?;
    }
    Ok(())
}

fn info(paths: &RipuhPaths) -> ServiceInfo {
    ServiceInfo {
        name: SERVICE.into(),
        display_name: "RIPUH Host".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: paths.program_root.join("ripuh-host.exe"),
        launch_arguments: vec!["host".into()],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    }
}

fn verify(service: &Service, paths: &RipuhPaths) -> Result<()> {
    let config = service.query_config().map_err(scm_error)?;
    let wrapper = paths.program_root.join("ripuh-host.exe");
    let expected = format!("\"{}\" host", wrapper.display());
    let alternate = format!("\"{}\" \"host\"", wrapper.display());
    let actual = config.executable_path.to_string_lossy();
    let system = config.account_name.as_deref().is_some_and(|account| {
        account.eq_ignore_ascii_case("LocalSystem")
            || account.eq_ignore_ascii_case(r"NT AUTHORITY\SYSTEM")
    });
    if !(actual.eq_ignore_ascii_case(&expected) || actual.eq_ignore_ascii_case(&alternate))
        || !system
        || config.service_type != ServiceType::OWN_PROCESS
    {
        return Err(RipuhError::Privilege(
            "Ripuh.Host SCM definition is not owned by RIPUH".into(),
        ));
    }
    administration::ordinary_path(&wrapper)?;
    Ok(())
}

fn open(paths: &RipuhPaths, access: ServiceAccess) -> Result<Option<Service>> {
    let scm = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(scm_error)?;
    match scm.open_service(SERVICE, access | ServiceAccess::QUERY_CONFIG) {
        Ok(service) => {
            verify(&service, paths)?;
            Ok(Some(service))
        }
        Err(windows_service::Error::Winapi(e)) if e.raw_os_error() == Some(1060) => Ok(None),
        Err(error) => Err(scm_error(error)),
    }
}

pub fn running_pid(paths: &RipuhPaths) -> Result<u32> {
    let service = open(paths, ServiceAccess::QUERY_STATUS)?.ok_or_else(|| {
        RipuhError::Message("Ripuh.Host is not installed; reinstall RIPUH".into())
    })?;
    let status = service.query_status().map_err(scm_error)?;
    if status.current_state != ServiceState::Running {
        return Err(RipuhError::Message(
            "Ripuh.Host is not running; check Windows Services".into(),
        ));
    }
    status
        .process_id
        .filter(|pid| *pid != 0)
        .ok_or_else(|| RipuhError::Message("Ripuh.Host has no running PID".into()))
}

pub fn request(paths: &RipuhPaths, operation: Operation) -> Result<()> {
    let pid = running_pid(paths)?;
    let bytes = protocol::encode(&Request::new(operation))?;
    Response::decode(&pipe::exchange(pid, &bytes)?)
}

/// Installer-only: stop the owned broker before replacing its image. Do not adopt an
/// unrelated service of the same name, and do not overwrite a running image.
pub fn stop_for_maintenance(paths: &RipuhPaths) -> Result<()> {
    if let Some(service) = open(paths, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP)? {
        stop_service(&service)?;
    }
    Ok(())
}

pub fn install(paths: &RipuhPaths) -> Result<()> {
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::CHANGE_CONFIG;
    let service = match open(paths, access)? {
        Some(service) => service,
        None => {
            let scm = ServiceManager::local_computer(
                None::<&str>,
                ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
            )
            .map_err(scm_error)?;
            scm.create_service(&info(paths), access | ServiceAccess::QUERY_CONFIG)
                .map_err(scm_error)?
        }
    };
    service.change_config(&info(paths)).map_err(scm_error)?;
    service
        .set_description("RIPUH local privileged broker")
        .map_err(scm_error)?;
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(3600)),
            reboot_msg: Some(OsString::new()),
            command: Some(OsString::new()),
            actions: Some(vec![ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(5),
            }]),
        })
        .map_err(scm_error)?;
    service
        .set_failure_actions_on_non_crash_failures(true)
        .map_err(scm_error)?;
    if service.query_status().map_err(scm_error)?.current_state != ServiceState::Running {
        service.start::<&OsStr>(&[]).map_err(scm_error)?;
        await_state(&service, ServiceState::Running)?;
    }
    request(paths, Operation::Ping)
}

pub fn uninstall(paths: &RipuhPaths) -> Result<()> {
    if let Some(service) = open(
        paths,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    )? {
        stop_service(&service)?;
        service.delete().map_err(scm_error)?;
    }
    Ok(())
}
