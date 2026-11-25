//! Native SCM adapter. No parsing localized `sc.exe` output or command-line shell escapes.

use super::{map_status, service_account, service_name};
use crate::app::AppConfig;
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError};
use crate::platform::{LogOptions, ServiceManager, ServiceStatus};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use windows_service::service::{
    Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceExitCode,
    ServiceFailureActions, ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState,
    ServiceType,
};
use windows_service::service_manager::{ServiceManager as Scm, ServiceManagerAccess};

pub struct WindowsServiceManager {
    wrapper: PathBuf,
}

pub(super) fn scm_error(error: windows_service::Error) -> RipuhError {
    RipuhError::Message(format!("Windows SCM: {error}"))
}

fn missing(error: &windows_service::Error) -> bool {
    matches!(error, windows_service::Error::Winapi(e) if e.raw_os_error() == Some(1060))
}

impl WindowsServiceManager {
    pub fn new(paths: &RipuhPaths) -> Self {
        Self {
            wrapper: paths.program_root.join("ripuh-host.exe"),
        }
    }

    fn info(&self, app: &AppConfig, start: ServiceStartType) -> ServiceInfo {
        ServiceInfo {
            name: service_name(&app.name).into(),
            display_name: format!("RIPUH: {}", app.name).into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: start,
            error_control: ServiceErrorControl::Normal,
            executable_path: self.wrapper.clone(),
            launch_arguments: vec!["app".into(), app.name.as_str().into()],
            dependencies: vec![],
            account_name: Some(service_account(&app.name).into()),
            account_password: None,
        }
    }

    fn open(&self, app: &AppConfig, access: ServiceAccess) -> Result<Service> {
        let manager =
            Scm::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(scm_error)?;
        let service = manager
            .open_service(
                service_name(&app.name),
                access | ServiceAccess::QUERY_CONFIG,
            )
            .map_err(scm_error)?;
        self.verify_owned(&service, app)?;
        Ok(service)
    }

    // QueryServiceConfig returns the full raw SCM command line. The account and exact
    // expected wrapper/argument combination must match before modifying a service.
    fn verify_owned(&self, service: &Service, app: &AppConfig) -> Result<()> {
        let config = service.query_config().map_err(scm_error)?;
        let expected = format!("\"{}\" app {}", self.wrapper.display(), app.name);
        let alternate = format!("\"{}\" \"app\" \"{}\"", self.wrapper.display(), app.name);
        let actual = config.executable_path.to_string_lossy();
        let account = service_account(&app.name);
        if !(actual.eq_ignore_ascii_case(&expected) || actual.eq_ignore_ascii_case(&alternate))
            || !config
                .account_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(account.as_str()))
            || config.service_type != ServiceType::OWN_PROCESS
        {
            return Err(RipuhError::Privilege(format!(
                "SCM service {} does not match the RIPUH-owned definition",
                service_name(&app.name)
            )));
        }
        Ok(())
    }

    pub fn create(&self, app: &AppConfig) -> Result<()> {
        if !self.wrapper.is_file() {
            return Err(RipuhError::Message(
                "ripuh-host.exe is missing; reinstall RIPUH".into(),
            ));
        }
        let manager = Scm::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .map_err(scm_error)?;
        // CreateService refuses a pre-existing name. Never adopt or overwrite an unknown unit.
        let service = manager
            .create_service(
                &self.info(app, ServiceStartType::OnDemand),
                ServiceAccess::CHANGE_CONFIG | ServiceAccess::DELETE | ServiceAccess::START,
            )
            .map_err(scm_error)?;
        let result = (|| -> Result<()> {
            service
                .set_description(&app.description)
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
            Ok(())
        })();
        if result.is_err() {
            service.delete().map_err(scm_error)?;
        }
        result
    }

    pub fn remove(&self, app: &AppConfig) -> Result<()> {
        let service = self.open(
            app,
            ServiceAccess::STOP | ServiceAccess::QUERY_STATUS | ServiceAccess::DELETE,
        )?;
        stop_service(&service)?;
        service.delete().map_err(scm_error)
    }

    fn set_start_type(&self, app: &AppConfig, start: ServiceStartType) -> Result<()> {
        let service = self.open(app, ServiceAccess::CHANGE_CONFIG)?;
        service
            .change_config(&self.info(app, start))
            .map_err(scm_error)
    }
}

pub(super) fn await_state(service: &Service, wanted: ServiceState) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let status = service.query_status().map_err(scm_error)?;
        if status.current_state == wanted {
            return Ok(());
        }
        if wanted == ServiceState::Running && status.current_state == ServiceState::Stopped {
            return Err(RipuhError::Message(format!(
                "service stopped during startup: {:?}",
                status.exit_code
            )));
        }
        if Instant::now() >= deadline {
            return Err(RipuhError::Message(format!(
                "SCM timed out waiting for {wanted:?}"
            )));
        }
        thread::sleep(Duration::from_millis(200));
    }
}

pub(super) fn stop_service(service: &Service) -> Result<()> {
    match service.query_status().map_err(scm_error)?.current_state {
        ServiceState::Stopped => return Ok(()),
        ServiceState::StopPending => {}
        ServiceState::StartPending => {
            await_state(service, ServiceState::Running)?;
            service.stop().map_err(scm_error)?;
        }
        _ => {
            service.stop().map_err(scm_error)?;
        }
    }
    await_state(service, ServiceState::Stopped)
}

impl ServiceManager for WindowsServiceManager {
    fn status(&self, app: &AppConfig) -> Result<ServiceStatus> {
        let manager =
            Scm::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(scm_error)?;
        let service = match manager.open_service(
            service_name(&app.name),
            ServiceAccess::QUERY_STATUS | ServiceAccess::QUERY_CONFIG,
        ) {
            Ok(service) => service,
            Err(error) if missing(&error) => {
                return Ok(ServiceStatus {
                    active_state: "not-found".into(),
                    sub_state: String::new(),
                    unit_file_state: "not-found".into(),
                    main_pid: None,
                });
            }
            Err(error) => return Err(scm_error(error)),
        };
        self.verify_owned(&service, app)?;
        let status = service.query_status().map_err(scm_error)?;
        let config = service.query_config().map_err(scm_error)?;
        Ok(map_status(
            status.current_state as u32,
            config.start_type == ServiceStartType::AutoStart,
            status.process_id,
            status.exit_code != ServiceExitCode::Win32(0),
        ))
    }

    fn start(&self, app: &AppConfig) -> Result<()> {
        crate::app::runtime::resolve(app)?;
        super::administration::ordinary_path(&app.environment_file)?;
        let service = self.open(app, ServiceAccess::START | ServiceAccess::QUERY_STATUS)?;
        match service.query_status().map_err(scm_error)?.current_state {
            ServiceState::Running => return Ok(()),
            ServiceState::StartPending => {}
            ServiceState::StopPending => {
                await_state(&service, ServiceState::Stopped)?;
                service.start::<&OsStr>(&[]).map_err(scm_error)?;
            }
            _ => {
                service.start::<&OsStr>(&[]).map_err(scm_error)?;
            }
        }
        await_state(&service, ServiceState::Running)
    }

    fn stop(&self, app: &AppConfig) -> Result<()> {
        stop_service(&self.open(app, ServiceAccess::STOP | ServiceAccess::QUERY_STATUS)?)
    }

    fn restart(&self, app: &AppConfig) -> Result<()> {
        self.stop(app)?;
        self.start(app)
    }

    fn enable(&self, app: &AppConfig) -> Result<()> {
        self.set_start_type(app, ServiceStartType::AutoStart)
    }

    fn disable(&self, app: &AppConfig) -> Result<()> {
        self.set_start_type(app, ServiceStartType::OnDemand)
    }

    fn logs(&self, _app: &AppConfig, _options: &LogOptions) -> Result<()> {
        Err(RipuhError::UnsupportedPlatform(
            "Windows application log capture is planned for W7".into(),
        ))
    }
}
