//! Resolve the real profile of the SCM service account before launching its application.
//! Known shared/system fallback profiles are rejected. Native two-account acceptance
//! must still prove actual profile uniqueness and isolation.
use crate::error::{Result, RipuhError};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{GetUserProfileDirectoryW, SHGetFolderPathW};

struct Token(HANDLE);
impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: Token owns the handle returned by OpenProcessToken.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn path_from_buffer(buffer: &[u16]) -> Result<PathBuf> {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    if !path.is_absolute() {
        return Err(RipuhError::Validation(
            "Windows account has no absolute profile path".into(),
        ));
    }
    Ok(path)
}

fn known_folder(csidl: i32) -> Result<PathBuf> {
    // SHGetFolderPathW resolves the token's known folder. CSIDL_FLAG_CREATE (0x8000)
    // requests creation under that account; no privileged broker traverses profile contents.
    let mut buffer = [0u16; 260];
    // SAFETY: the current account is selected by a null token; buffer is MAX_PATH UTF-16 units.
    let status = unsafe {
        SHGetFolderPathW(
            null_mut(),
            csidl | 0x8000,
            null_mut(),
            0,
            buffer.as_mut_ptr(),
        )
    };
    if status < 0 {
        return Err(RipuhError::Message(format!(
            "Windows profile folder lookup failed: HRESULT 0x{:08x}",
            status as u32
        )));
    }
    path_from_buffer(&buffer)
}

fn writable(path: &Path) -> Result<()> {
    let probe = path.join(format!(".ripuh-profile-probe-{}", uuid::Uuid::new_v4()));
    // Run as the app identity. create_new avoids clobbering any existing application data.
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|error| crate::error::io_error(path, error))?;
    drop(file);
    std::fs::remove_file(&probe)?;
    Ok(())
}

pub(super) fn standard_environment() -> Result<[(&'static str, PathBuf); 3]> {
    let mut handle = null_mut();
    // SAFETY: handle is an out pointer and the current process pseudo-handle is valid.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let token = Token(handle);
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    // SAFETY: buffer has the declared length and token remains open.
    if unsafe { GetUserProfileDirectoryW(token.0, buffer.as_mut_ptr(), &mut length) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let profile = path_from_buffer(&buffer)?;
    // CSIDL_PROFILE, CSIDL_APPDATA, CSIDL_LOCAL_APPDATA. These standard paths are
    // also available to runtimes such as Java via the OS's known-folder APIs.
    let shell_profile = known_folder(0x28)?;
    let roaming = known_folder(0x1a)?;
    let local = known_folder(0x1c)?;
    let root = profile.canonicalize()?;
    let name = root
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "systemprofile" | "localservice" | "networkservice" | "default" | "default user" | "public"
    ) || shell_profile.canonicalize()? != root
    {
        return Err(RipuhError::Validation(
            "Windows service account has no dedicated loaded profile".into(),
        ));
    }
    let roaming_root = roaming.canonicalize()?;
    let local_root = local.canonicalize()?;
    if roaming_root == root
        || local_root == root
        || roaming_root == local_root
        || !roaming_root.starts_with(&root)
        || !local_root.starts_with(&root)
    {
        return Err(RipuhError::Validation(
            "Windows app-data folders are not distinct directories inside the service profile"
                .into(),
        ));
    }
    for path in [&profile, &roaming, &local] {
        writable(path)?;
    }
    Ok([
        ("USERPROFILE", profile),
        ("APPDATA", roaming),
        ("LOCALAPPDATA", local),
    ])
}
