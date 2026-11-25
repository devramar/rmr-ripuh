//! Child process containment for the SCM wrapper. Start suspended so no descendant can escape
//! before the process is attached to a kill-on-close Windows Job Object.

use crate::app::AppConfig;
use crate::error::{Result, RipuhError};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::ptr::null;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{
    AllocConsole, CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    GetExitCodeProcess, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns exactly one non-null Win32 handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn os_error() -> RipuhError {
    std::io::Error::last_os_error().into()
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn environment(app: &AppConfig) -> Result<Vec<u16>> {
    // No shell expansion or executable statements. Windows environment keys are case insensitive.
    let mut vars: BTreeMap<OsString, (OsString, OsString)> = std::env::vars_os()
        .map(|(k, v)| (k.to_ascii_uppercase(), (k, v)))
        .collect();
    // SCM loads the service identity's profile. Read standard OS paths from the
    // current token, not from a machine/global environment inherited from services.exe.
    for (key, path) in super::profile::standard_environment()? {
        vars.insert(key.into(), (key.into(), path.into_os_string()));
    }
    let text = std::fs::read_to_string(&app.environment_file)?;
    for (key, value) in super::parse_environment(&text)? {
        let key = OsString::from(key);
        vars.insert(key.to_ascii_uppercase(), (key, value.into()));
    }
    let mut block = Vec::new();
    for (_, (key, value)) in vars {
        block.extend(key.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

pub(super) struct AppProcess {
    job: Handle,
    process: Handle,
    pid: u32,
    console: bool,
}

impl AppProcess {
    pub fn launch(app: &AppConfig, working: &std::path::Path) -> Result<Self> {
        let executable = working.join(&app.entrypoint);
        let executable_wide = wide(executable.as_os_str());
        let working_wide = wide(working.as_os_str());
        let mut command = wide(OsStr::new(&format!("\"{}\"", executable.display())));
        let environment = environment(app)?;
        // SAFETY: all pointers refer to initialized buffers/structs for the duration of the calls.
        // The service runs in its own session-0 process, so allocating a console is best effort.
        unsafe {
            let console = AllocConsole() != 0;
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(os_error());
            }
            let job = Handle(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) == 0
            {
                return Err(os_error());
            }
            let mut startup: STARTUPINFOW = std::mem::zeroed();
            startup.cb = std::mem::size_of_val(&startup) as u32;
            let mut info: PROCESS_INFORMATION = std::mem::zeroed();
            if CreateProcessW(
                executable_wide.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                working_wide.as_ptr(),
                &startup,
                &mut info,
            ) == 0
            {
                return Err(os_error());
            }
            let process = Handle(info.hProcess);
            let thread = Handle(info.hThread);
            if AssignProcessToJobObject(job.0, process.0) == 0 || ResumeThread(thread.0) == u32::MAX
            {
                let error = os_error();
                TerminateProcess(process.0, 1);
                return Err(error);
            }
            Ok(Self {
                job,
                process,
                pid: info.dwProcessId,
                console,
            })
        }
    }

    pub fn wait(&self, millis: u32) -> Result<Option<u32>> {
        // SAFETY: process handle remains valid while self is borrowed.
        unsafe {
            match WaitForSingleObject(self.process.0, millis) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    if GetExitCodeProcess(self.process.0, &mut code) == 0 {
                        return Err(os_error());
                    }
                    Ok(Some(code))
                }
                _ => Err(os_error()),
            }
        }
    }

    pub fn stop(&self) -> Result<()> {
        // CTRL_BREAK is best-effort (GUI applications and detached consoles may ignore it).
        // Always terminate remaining descendants, even when the main process exits gracefully.
        unsafe {
            if self.console && GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, self.pid) != 0 {
                let _ = self.wait(10_000)?;
            }
            if TerminateJobObject(self.job.0, 1) == 0 {
                return Err(os_error());
            }
        }
        if self.wait(5_000)?.is_none() {
            return Err(RipuhError::Message(
                "child did not terminate after job stop".into(),
            ));
        }
        Ok(())
    }
}
