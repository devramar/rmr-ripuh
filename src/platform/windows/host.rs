//! SCM entrypoint dispatches to either the W3 host broker or one W2 app service.
//! App wrappers never escalate the child identity.

use super::{process::AppProcess, scm::scm_error, service_name, validate_w2_app};
use crate::app::{AppName, AppRegistry};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError};
use std::ffi::OsString;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{
    self, ServiceControlHandlerResult, ServiceStatusHandle,
};
use windows_service::{define_windows_service, service_dispatcher};

static APP: OnceLock<AppName> = OnceLock::new();
define_windows_service!(service_main, run_service_main);

pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 2 && args[1] == "host" {
        return super::broker::run();
    }
    if args.len() != 3 || args[1] != "app" {
        return Err(RipuhError::Message(
            "usage: ripuh-host host | app <name> (started by SCM)".into(),
        ));
    }
    let app = AppName::parse(args[2].as_str())?;
    let service = service_name(&app);
    APP.set(app)
        .map_err(|_| RipuhError::Message("service identity already set".into()))?;
    service_dispatcher::start(service, service_main).map_err(scm_error)
}

fn run_service_main(_args: Vec<OsString>) {
    if let Some(app) = APP.get() {
        if let Err(error) = run_app(app) {
            eprintln!("{error}");
        }
    }
}

pub(super) fn report(handle: &ServiceStatusHandle, state: ServiceState, code: u32) -> Result<()> {
    let pending = matches!(
        state,
        ServiceState::StartPending | ServiceState::StopPending
    );
    handle
        .set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: if pending { 1 } else { 0 },
            wait_hint: if pending {
                Duration::from_secs(25)
            } else {
                Duration::ZERO
            },
            process_id: None,
        })
        .map_err(scm_error)
}

fn run_app(name: &AppName) -> Result<()> {
    let stopping = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&stopping);
    let handle = service_control_handler::register(service_name(name), move |event| match event {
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
        let app = AppRegistry::new(paths.clone()).load(name)?;
        validate_w2_app(&app, &paths.apps_root, &paths.env_dir)?;
        let target = crate::app::runtime::resolve(&app)?;
        super::administration::ordinary_path(&app.environment_file)?;
        let child = AppProcess::launch(&app, &target.directory)?;
        report(&handle, ServiceState::Running, 0)?;
        loop {
            if stopping.load(Ordering::Acquire) {
                report(&handle, ServiceState::StopPending, 0)?;
                child.stop()?;
                return Ok(());
            }
            if let Some(code) = child.wait(200)? {
                // An unsolicited exit (even code 0) is a failure for a long-running app.
                // Dropping the job also kills descendants; SCM owns the restart policy.
                return Err(RipuhError::Message(format!(
                    "application exited unexpectedly ({code})"
                )));
            }
        }
    })();
    report(
        &handle,
        ServiceState::Stopped,
        if result.is_ok() { 0 } else { 1067 },
    )?;
    result
}
