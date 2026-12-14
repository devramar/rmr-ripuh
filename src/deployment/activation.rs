//! Shared activation uses a small trusted release-ID file, not a link.
//! The service resolves it once at launch; already-running processes keep their old directory.
use crate::deployment::ReleaseId;
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use std::fs;
use std::path::{Path, PathBuf};

/// Conservative Windows filename policy, also testable from Linux. Reject NTFS aliases,
/// device names, alternate data streams and names Win32 silently normalizes.
pub fn validate_component(name: &str) -> Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with(['.', ' '])
        || !name.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*', '~'])
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
        )
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return Err(RipuhError::Validation(format!(
            "unsafe Windows path component '{name}'"
        )));
    }
    Ok(())
}

pub fn marker(root: &Path) -> PathBuf {
    root.join("active-release")
}

/// Do not accept a case-insensitive alias or a link as an installed release.
pub fn installed(root: &Path, id: &ReleaseId) -> Result<PathBuf> {
    validate_component(id.as_str())?;
    let releases = root.join("releases");
    check_ordinary(&releases)?;
    let path = releases.join(id.as_str());
    check_ordinary(&path)?;
    let mut exact = false;
    for entry in fs::read_dir(&releases).map_err(|e| io_error(&releases, e))? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().eq_ignore_ascii_case(id.as_str()) {
            if name.as_os_str() != std::ffi::OsStr::new(id.as_str())
                || exact
                || !entry.file_type()?.is_dir()
            {
                return Err(RipuhError::Validation(format!(
                    "release '{id}' has an invalid or aliased directory"
                )));
            }
            exact = true;
        }
    }
    if !exact {
        return Err(RipuhError::Validation(format!(
            "release '{id}' is not installed"
        )));
    }
    Ok(path)
}

pub fn current(root: &Path) -> Result<Option<ReleaseId>> {
    let path = marker(root);
    check_ordinary(&path)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(&path, e)),
    };
    if !metadata.is_file() || metadata.len() > 97 {
        return Err(RipuhError::Validation(
            "invalid active-release marker".into(),
        ));
    }
    let text = fs::read_to_string(&path).map_err(|e| io_error(&path, e))?;
    let id = ReleaseId::parse(text.strip_suffix('\n').unwrap_or(&text))?;
    installed(root, &id)?;
    Ok(Some(id))
}

pub fn activate(root: &Path, id: &ReleaseId) -> Result<()> {
    installed(root, id)?;
    // Validate an existing marker before replacing it, rather than adopting arbitrary state.
    current(root)?;
    write_atomic(&marker(root), format!("{id}\n").as_bytes(), 0o644)
}

pub fn clear(root: &Path) -> Result<()> {
    if current(root)?.is_some() {
        let path = marker(root);
        fs::remove_file(&path).map_err(|e| io_error(&path, e))?;
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn check_ordinary(path: &Path) -> Result<()> {
    crate::platform::windows::administration::ordinary_path(path)
}

#[cfg(not(windows))]
pub(crate) fn check_ordinary(path: &Path) -> Result<()> {
    // Portable tests use an isolated real directory; never follow a symbolic link there either.
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(RipuhError::Validation(format!(
                    "linked path: {}",
                    ancestor.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(ancestor, e)),
        }
    }
    Ok(())
}
