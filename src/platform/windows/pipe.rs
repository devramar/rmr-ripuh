//! Local-only, bounded request/reply transport. Keep the first pipe instance alive across
//! connections so another process cannot claim the endpoint between requests.
use super::protocol::MAX_FRAME;
use crate::error::{Result, RipuhError};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::{
    Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_NOWAIT, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    SetNamedPipeHandleState,
};

pub const NAME: &str = r"\\.\pipe\Ripuh.Host.v1";
const SDDL: &str = "O:SYG:SYD:P(A;;GA;;;SY)(A;;GA;;;BA)";
const POLL: Duration = Duration::from_millis(25);
const IO_TIMEOUT: Duration = Duration::from_secs(5);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct Server(File);
impl Server {
    pub fn create() -> Result<Self> {
        // SAFETY: descriptor is allocated by Windows; CreateNamedPipe copies the ACL.
        // No inherited handle, one instance, explicit protected DACL, and no remote clients.
        unsafe {
            let mut descriptor = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(SDDL).as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let handle = CreateNamedPipeW(
                wide(NAME).as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX_FRAME as u32,
                MAX_FRAME as u32,
                0,
                &attributes,
            );
            let error = std::io::Error::last_os_error();
            LocalFree(descriptor);
            if handle == INVALID_HANDLE_VALUE {
                return Err(error.into());
            }
            Ok(Self(File::from_raw_handle(handle)))
        }
    }

    pub fn accept(&mut self, stop: &AtomicBool) -> Result<bool> {
        while !stop.load(Ordering::Acquire) {
            // SAFETY: the handle remains owned by self; nonblocking pipe uses no OVERLAPPED.
            // A nonzero NOWAIT return only means the instance is listening.
            if unsafe { ConnectNamedPipe(self.0.as_raw_handle(), null_mut()) } != 0 {
                continue;
            }
            let error = std::io::Error::last_os_error();
            match error.raw_os_error() {
                Some(535) => return Ok(true),     // ERROR_PIPE_CONNECTED
                Some(536) => thread::sleep(POLL), // ERROR_PIPE_LISTENING
                Some(232) => self.disconnect(),   // client closed before connect
                _ => return Err(error.into()),
            }
        }
        Ok(false)
    }

    pub fn serve_one(
        &mut self,
        stop: &AtomicBool,
        dispatch: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
    ) -> Result<()> {
        let result = (|| {
            let request = read_frame(&mut self.0, IO_TIMEOUT, Some(stop))?;
            let response = dispatch(&request)?;
            // A committed operation is not rolled back just because the caller disconnects.
            write_frame(&mut self.0, &response, IO_TIMEOUT)?;
            // Wait for the client's acknowledgement before disconnecting; otherwise Windows
            // may discard unread response bytes. No unbounded FlushFileBuffers call.
            let ack = read_frame(&mut self.0, IO_TIMEOUT, Some(stop))?;
            if ack.as_slice() != b"ack" {
                return Err(RipuhError::Message("invalid broker acknowledgement".into()));
            }
            Ok(())
        })();
        self.disconnect();
        result
    }

    fn disconnect(&self) {
        // SAFETY: handle is valid; a disconnected client is harmless.
        unsafe {
            DisconnectNamedPipe(self.0.as_raw_handle());
        }
    }
}

pub fn exchange(expected_pid: u32, request: &[u8]) -> Result<Vec<u8>> {
    let deadline = Instant::now() + IO_TIMEOUT;
    let mut pipe = loop {
        // SECURITY_IDENTIFICATION: a pipe server cannot impersonate the operator's token.
        // OpenOptionsExt adds SECURITY_SQOS_PRESENT to these flags.
        match OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(0x0001_0000)
            .open(NAME)
        {
            Ok(file) => break file,
            Err(error) if error.raw_os_error() == Some(231) && Instant::now() < deadline => {
                thread::sleep(POLL)
            }
            Err(error) => {
                return Err(RipuhError::Message(format!(
                    "open local RIPUH broker (requires elevated Administrator): {error}"
                )));
            }
        }
    };
    // SAFETY: these calls use an owned pipe handle and stack-allocated output values.
    unsafe {
        let mut pid = 0;
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if pid != expected_pid {
            return Err(RipuhError::Privilege(
                "pipe server does not match the SCM Ripuh.Host process".into(),
            ));
        }
        let mode = PIPE_NOWAIT | PIPE_READMODE_BYTE;
        if SetNamedPipeHandleState(pipe.as_raw_handle(), &mode, null(), null()) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    write_frame(&mut pipe, request, IO_TIMEOUT)?;
    let response = read_frame(&mut pipe, Duration::from_secs(180), None)?;
    write_frame(&mut pipe, b"ack\n", IO_TIMEOUT)?;
    Ok(response)
}

fn read_frame(pipe: &mut File, timeout: Duration, stop: Option<&AtomicBool>) -> Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        if Instant::now() >= deadline || stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            return Err(RipuhError::Message(
                "broker read cancelled or timed out; operation outcome may be unknown".into(),
            ));
        }
        match pipe.read(&mut buffer) {
            Ok(0) => return Err(RipuhError::Message("broker disconnected".into())),
            Ok(count) => {
                bytes.extend_from_slice(&buffer[..count]);
                if bytes.len() > MAX_FRAME {
                    return Err(RipuhError::Message("broker frame exceeds limit".into()));
                }
                if let Some(end) = bytes.iter().position(|b| *b == b'\n') {
                    if end + 1 != bytes.len() {
                        return Err(RipuhError::Message(
                            "unexpected trailing broker data".into(),
                        ));
                    }
                    bytes.truncate(end);
                    return Ok(bytes);
                }
            }
            Err(error) if error.raw_os_error() == Some(232) => thread::sleep(POLL), // ERROR_NO_DATA
            Err(error) => return Err(error.into()),
        }
    }
}

fn write_frame(pipe: &mut File, mut bytes: &[u8], timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while !bytes.is_empty() {
        if Instant::now() >= deadline {
            return Err(RipuhError::Message("broker write timed out".into()));
        }
        match pipe.write(bytes) {
            Ok(0) => thread::sleep(POLL),
            Ok(count) => bytes = &bytes[count..],
            Err(error) if error.raw_os_error() == Some(232) => thread::sleep(POLL),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
