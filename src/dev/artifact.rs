//! Prepare an immutable, bounded local upload snapshot. Never extract build archives.
use super::model::HostProfile;
use super::paths::{DevPaths, secure_dir};
use crate::app::AppName;
use crate::deployment::artifact::{
    ArtifactManifest, ArtifactName, MAX_ARCHIVE_BYTES, bounded_tar, finish_tar,
    inspect_artifact_for_runtime, preparation_path, read_checksum_file, scan_archive, sha256_file,
};
use crate::error::{Result, RipuhError, io_error};
use flate2::{Compression, write::GzEncoder};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::TempDir;
use uuid::Uuid;

#[derive(Clone, Debug, Default)]
pub struct UploadMetadata {
    pub version: Option<String>,
    pub git_commit: Option<String>,
    pub runtime: Option<String>,
    pub configuration: Option<String>,
}

/// Owns the snapshot until transport completes (including error returns).
#[derive(Debug)]
pub struct PreparedArtifact {
    path: PathBuf,
    name: ArtifactName,
    _directory: TempDir,
}

impl PreparedArtifact {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn name(&self) -> &ArtifactName {
        &self.name
    }
}

pub fn prepare_upload(
    paths: &DevPaths,
    profile: &HostProfile,
    app: &AppName,
    input: &Path,
    stdin: &mut impl Read,
    metadata: &UploadMetadata,
) -> Result<PreparedArtifact> {
    validate_options(metadata)?;
    paths.ensure()?;
    let directory = tempfile::Builder::new()
        .prefix("upload-")
        .tempdir_in(&paths.root)?;
    prepare_in(
        directory,
        profile.runtime.as_deref(),
        profile.platform,
        app,
        input,
        stdin,
        metadata,
    )
}

/// Prepare a local artifact using the same validation and metadata rules as uploads.
/// No server profile, deployment identity or SSH connection is involved.
pub fn prepare_local_upload(
    app: &AppName,
    input: &Path,
    stdin: &mut impl Read,
    metadata: &UploadMetadata,
) -> Result<PreparedArtifact> {
    validate_options(metadata)?;
    let runtime = crate::deployment::host_runtime();
    let directory = tempfile::Builder::new().prefix("ripuh-upload-").tempdir()?;
    prepare_in(
        directory,
        Some(&runtime),
        Some(crate::platform::HostPlatform::current()),
        app,
        input,
        stdin,
        metadata,
    )
}

fn prepare_in(
    directory: TempDir,
    known_runtime: Option<&str>,
    platform: Option<crate::platform::HostPlatform>,
    app: &AppName,
    input: &Path,
    stdin: &mut impl Read,
    metadata: &UploadMetadata,
) -> Result<PreparedArtifact> {
    secure_dir(directory.path())?;
    let snapshot = directory.path().join("source.tar.gz");
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&snapshot)?;
    let from_stdin = input.as_os_str() == "-";
    let source_path = if from_stdin {
        None
    } else {
        Some(
            input
                .canonicalize()
                .map_err(|error| io_error(input, error))?,
        )
    };
    if let Some(source_path) = &source_path {
        let info = fs::metadata(source_path).map_err(|error| io_error(source_path, error))?;
        if !info.is_file() || info.len() > MAX_ARCHIVE_BYTES {
            return Err(RipuhError::Validation(
                "upload source must be a regular file no larger than 512 MiB".into(),
            ));
        }
        let source = File::open(source_path).map_err(|error| io_error(source_path, error))?;
        if !source.metadata()?.is_file() {
            return Err(RipuhError::Validation(
                "upload source is not a regular file".into(),
            ));
        }
        spool(source, &mut output)?;
    } else {
        spool(stdin, &mut output)?;
    }
    output.flush()?;
    drop(output);
    let digest = sha256_file(&snapshot)?;
    if let Some(source_path) = &source_path {
        verify_source_sidecar(input, &digest)?;
        if source_path.as_path() != input {
            verify_source_sidecar(source_path, &digest)?;
        }
    }

    // Validate every member before generating anything. A malformed manifest is an error,
    // not an invitation to replace it. Runtime-specific checks follow below.
    let scan = scan_archive(&snapshot, None, true)?;
    let supplied_manifest = scan.manifest.is_some();
    let manifest = match scan.manifest {
        Some(manifest) => {
            if manifest.application != app.as_str() {
                return Err(RipuhError::Validation(format!(
                    "artifact application mismatch: target {app}, artifact {}",
                    manifest.application
                )));
            }
            for (label, supplied, actual) in [
                (
                    "version",
                    metadata.version.as_deref(),
                    Some(manifest.version.as_str()),
                ),
                (
                    "runtime",
                    metadata.runtime.as_deref(),
                    Some(manifest.runtime.as_str()),
                ),
                (
                    "configuration",
                    metadata.configuration.as_deref(),
                    Some(manifest.configuration.as_str()),
                ),
                (
                    "git-commit",
                    metadata.git_commit.as_deref(),
                    manifest.git_commit.as_deref(),
                ),
            ] {
                if supplied.is_some() && supplied != actual {
                    return Err(RipuhError::Validation(format!(
                        "--{label} conflicts with canonical artifact manifest"
                    )));
                }
            }
            resolve_runtime(known_runtime, platform, Some(&manifest.runtime))?;
            manifest
        }
        None => {
            let runtime = resolve_runtime(known_runtime, platform, metadata.runtime.as_deref())?;
            let created_utc = utc_timestamp(SystemTime::now())?;
            let version = metadata.version.clone().unwrap_or_else(|| {
                format!(
                    "{}-{}",
                    created_utc.replace(['-', ':'], ""),
                    Uuid::new_v4().simple()
                )
            });
            ArtifactManifest {
                schema: 1,
                application: app.to_string(),
                version,
                created_utc,
                runtime,
                configuration: metadata
                    .configuration
                    .clone()
                    .unwrap_or_else(|| "Release".into()),
                git_commit: metadata.git_commit.clone(),
            }
        }
    };
    let name = ArtifactName::parse_base(&format!(
        "{}_{}_{}",
        manifest.application, manifest.version, manifest.runtime
    ))?;
    // Avoid accepting a path-shaped or otherwise ambiguous release ID through concatenation.
    if name.app.as_str() != manifest.application
        || name.release.as_str() != manifest.version
        || name.runtime != manifest.runtime
    {
        return Err(RipuhError::Validation("invalid artifact identity".into()));
    }
    crate::deployment::activation::validate_component(name.release.as_str())?;
    if let Some(source_path) = source_path.as_ref().filter(|_| supplied_manifest) {
        // Canonical-looking names are assertions, including the resolved name
        // of an alias. They cannot silently relabel existing metadata.
        for original_path in [input, source_path.as_path()] {
            if ArtifactName::from_archive_path(original_path).is_ok_and(|original| original != name)
            {
                return Err(RipuhError::Validation(
                    "canonical filename conflicts with artifact manifest".into(),
                ));
            }
        }
    }
    let path = directory.path().join(name.archive_filename());
    if supplied_manifest {
        // Keep already prepared archives byte-for-byte intact (including stdin input).
        // The spool name is reserved but a valid canonical name can never equal it.
        fs::rename(&snapshot, &path)?;
    } else {
        repack(&snapshot, &path, &manifest)?;
    }
    let canonical_digest = sha256_file(&path)?;
    inspect_artifact_for_runtime(&path, &name, &canonical_digest, &name.runtime)?;
    Ok(PreparedArtifact {
        path,
        name,
        _directory: directory,
    })
}

fn verify_source_sidecar(source: &Path, digest: &str) -> Result<()> {
    let mut sidecar = source.as_os_str().to_os_string();
    sidecar.push(".sha256");
    let sidecar = PathBuf::from(sidecar);
    match fs::symlink_metadata(&sidecar) {
        Ok(info) => {
            if !info.is_file() || info.len() > 4096 {
                return Err(RipuhError::Validation(
                    "source checksum sidecar must be a small regular file".into(),
                ));
            }
            if read_checksum_file(&sidecar)? != digest {
                return Err(RipuhError::Validation(
                    "source checksum sidecar does not match archive".into(),
                ));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(&sidecar, error)),
    }
    Ok(())
}

fn validate_options(metadata: &UploadMetadata) -> Result<()> {
    if let Some(version) = &metadata.version {
        crate::deployment::ReleaseId::parse(version.clone())?;
        crate::deployment::activation::validate_component(version)?;
    }
    if let Some(label) = &metadata.configuration {
        if label.trim().is_empty() || label.len() > 256 || label.chars().any(char::is_control) {
            return Err(RipuhError::Validation(
                "--configuration must be a nonempty build label (at most 256 bytes)".into(),
            ));
        }
    }
    if let Some(hash) = &metadata.git_commit {
        if !(7..=64).contains(&hash.len()) || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(RipuhError::Validation(
                "--git-commit must be a hexadecimal Git hash (7–64 characters)".into(),
            ));
        }
    }
    Ok(())
}

fn resolve_runtime(
    known_runtime: Option<&str>,
    platform: Option<crate::platform::HostPlatform>,
    explicit: Option<&str>,
) -> Result<String> {
    let runtime = explicit.or(known_runtime).ok_or_else(|| {
        RipuhError::Validation(
            "target runtime is not cached; specify --runtime (e.g. linux-x64)".into(),
        )
    })?;
    if !matches!(runtime, "linux-x64" | "linux-arm64" | "windows-x64") {
        return Err(RipuhError::Validation(format!(
            "unsupported artifact runtime '{runtime}'"
        )));
    }
    if known_runtime.is_some_and(|known| known != runtime)
        || platform.is_some_and(|platform| !runtime.starts_with(platform.as_str()))
    {
        return Err(RipuhError::Validation(format!(
            "artifact runtime '{runtime}' conflicts with server profile"
        )));
    }
    Ok(runtime.to_owned())
}

fn spool(input: impl Read, output: &mut File) -> Result<()> {
    let count = io::copy(&mut input.take(MAX_ARCHIVE_BYTES + 1), output)?;
    if count == 0 || count > MAX_ARCHIVE_BYTES {
        return Err(RipuhError::Validation(
            "upload must contain a nonempty gzip tar archive no larger than 512 MiB".into(),
        ));
    }
    Ok(())
}

fn repack(source: &Path, target: &Path, manifest: &ArtifactManifest) -> Result<()> {
    let mut archive = bounded_tar(source)?;
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    // Bound compressed output while writing, not just after finishing.
    let encoder = GzEncoder::new(
        BoundedOutput {
            file: output,
            remaining: MAX_ARCHIVE_BYTES,
        },
        Compression::default(),
    );
    let mut builder = tar::Builder::new(encoder);
    let json = serde_json::to_vec_pretty(manifest).map_err(|error| {
        RipuhError::Message(format!("could not encode artifact manifest: {error}"))
    })?;
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_size(json.len() as u64);
    builder.append_data(&mut header, "artifact.json", json.as_slice())?;
    for item in archive.entries()? {
        let mut entry = item?;
        let kind = entry.header().entry_type();
        let Some(path) = preparation_path(&entry.path_bytes(), kind.is_dir())? else {
            continue;
        };
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(entry.size());
        header.set_mode(entry.header().mode()? & 0o777);
        header.set_mtime(entry.header().mtime().unwrap_or(0));
        builder.append_data(&mut header, path, &mut entry)?;
    }
    finish_tar(archive.into_inner())?;
    let encoder = builder.into_inner()?;
    encoder.finish()?.flush()?;
    Ok(())
}

struct BoundedOutput {
    file: File,
    remaining: u64,
}
impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(io::Error::other(
                "prepared artifact exceeds compressed size limit",
            ));
        }
        let count = self.file.write(bytes)?;
        self.remaining -= count as u64;
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

// UTC without a new date/time dependency. SystemTime is nonnegative here; the
// loop is bounded by the four-digit calendar range accepted for generated IDs.
fn utc_timestamp(time: SystemTime) -> Result<String> {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| RipuhError::Validation("system clock predates Unix epoch".into()))?
        .as_secs();
    let mut days = seconds / 86_400;
    let mut year = 1970;
    let leap = |year: u64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    while days >= if leap(year) { 366 } else { 365 } {
        days -= if leap(year) { 366 } else { 365 };
        year += 1;
        if year > 9999 {
            return Err(RipuhError::Validation(
                "system clock exceeds supported calendar range".into(),
            ));
        }
    }
    let months = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1;
    for length in months {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    Ok(format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}Z",
        days + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utc_calendar_boundaries() {
        use std::time::Duration;
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (951_868_800, "2000-03-01T00:00:00Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(
                utc_timestamp(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap(),
                expected
            );
        }
    }
}
