//! Artifact identity, checksum verification, hostile archive inspection, and safe extraction.
//!
//! Artifacts are treated as untrusted input even after SSH transport succeeds. Inspection
//! rejects traversal, links, special files, duplicates, oversized archives, and metadata
//! that disagrees with the filename before extraction is allowed into staging.

use crate::app::AppName;
use crate::error::{Result, RipuhError, io_error};
use flate2::read::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Component, Path};

pub const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_UNCOMPRESSED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_ARCHIVE_MEMBERS: usize = 20_000;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ReleaseId(String);

impl ReleaseId {
    pub fn parse(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let valid = (1..=96).contains(&value.len())
            && !value.starts_with('.')
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if !valid {
            return Err(RipuhError::Validation(format!(
                "release id '{value}' must be 1-96 ASCII characters using letters, digits, '.', '_' or '-'"
            )));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ReleaseId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArtifactName {
    pub app: AppName,
    pub release: ReleaseId,
    pub runtime: String,
}

impl ArtifactName {
    pub fn parse_base(base: &str) -> Result<Self> {
        let (app, rest) = base
            .split_once('_')
            .ok_or_else(|| RipuhError::Validation(format!("invalid artifact name '{base}'")))?;
        let (release, runtime) = rest
            .rsplit_once('_')
            .ok_or_else(|| RipuhError::Validation(format!("invalid artifact name '{base}'")))?;

        let runtime_valid = (1..=32).contains(&runtime.len())
            && runtime
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        if !runtime_valid {
            return Err(RipuhError::Validation(format!(
                "invalid artifact runtime '{runtime}'"
            )));
        }

        Ok(Self {
            app: AppName::parse(app)?,
            release: ReleaseId::parse(release)?,
            runtime: runtime.to_owned(),
        })
    }

    pub fn from_archive_path(path: &Path) -> Result<Self> {
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| RipuhError::Validation("artifact filename must be UTF-8".to_owned()))?;
        let base = filename
            .strip_suffix(".tar.gz")
            .ok_or_else(|| RipuhError::Validation("artifact must end in .tar.gz".to_owned()))?;
        Self::parse_base(base)
    }

    pub fn base(&self) -> String {
        format!("{}_{}_{}", self.app, self.release, self.runtime)
    }

    pub fn archive_filename(&self) -> String {
        format!("{}.tar.gz", self.base())
    }

    pub fn checksum_filename(&self) -> String {
        format!("{}.tar.gz.sha256", self.base())
    }

    pub fn ready_filename(&self) -> String {
        format!("{}.ready", self.base())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactManifest {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub application: String,
    pub version: String,
    pub created_utc: String,
    pub runtime: String,
    pub configuration: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<String>,
}

fn default_schema() -> u32 {
    1
}

#[derive(Clone, Debug)]
pub struct InspectedArtifact {
    pub name: ArtifactName,
    pub manifest: ArtifactManifest,
    pub checksum: String,
    pub uncompressed_bytes: u64,
    pub members: usize,
}

pub fn read_checksum_file(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).map_err(|error| io_error(path, error))?;
    parse_checksum(&text)
}

pub fn parse_checksum(text: &str) -> Result<String> {
    let hash = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(RipuhError::Validation(
            "SHA-256 checksum must contain exactly 64 hexadecimal characters".to_owned(),
        ));
    }
    Ok(hash)
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let metadata = fs::metadata(path).map_err(|error| io_error(path, error))?;
    if !metadata.is_file() {
        return Err(RipuhError::Validation(format!(
            "artifact is not a regular file: {}",
            path.display()
        )));
    }
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(RipuhError::Validation(format!(
            "artifact exceeds {MAX_ARCHIVE_BYTES} byte limit"
        )));
    }

    let mut file = File::open(path).map_err(|error| io_error(path, error))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| io_error(path, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn inspect_artifact(
    path: &Path,
    expected_name: &ArtifactName,
    expected_checksum: &str,
) -> Result<InspectedArtifact> {
    inspect_artifact_for_runtime(path, expected_name, expected_checksum, &host_runtime())
}

/// Workstation validation uses the remote runtime, never the workstation OS.
pub fn inspect_artifact_for_runtime(
    path: &Path,
    expected_name: &ArtifactName,
    expected_checksum: &str,
    runtime: &str,
) -> Result<InspectedArtifact> {
    let expected_checksum = parse_checksum(expected_checksum)?;
    let actual_checksum = sha256_file(path)?;
    if actual_checksum != expected_checksum {
        return Err(RipuhError::Validation(format!(
            "artifact checksum mismatch: expected {expected_checksum}, got {actual_checksum}"
        )));
    }
    super::activation::validate_component(expected_name.release.as_str())?;
    let scan = scan_archive(path, Some(runtime), false)?;
    let manifest = scan.manifest.ok_or_else(|| {
        RipuhError::Validation("artifact.json is required at archive root".to_owned())
    })?;
    validate_manifest(&manifest, expected_name, runtime)?;
    Ok(InspectedArtifact {
        name: expected_name.clone(),
        manifest,
        checksum: actual_checksum,
        uncompressed_bytes: scan.total,
        members: scan.members,
    })
}

// Include bounded tar headers, padding and extension records in the decompression budget.
const MAX_TAR_STREAM_BYTES: u64 = MAX_UNCOMPRESSED_BYTES + 64 * 1024 * 1024;

pub(crate) struct ArchiveScan {
    pub manifest: Option<ArtifactManifest>,
    total: u64,
    members: usize,
}

pub(crate) fn bounded_tar(path: &Path) -> Result<tar::Archive<io::Take<MultiGzDecoder<File>>>> {
    let file = File::open(path).map_err(|error| io_error(path, error))?;
    Ok(tar::Archive::new(
        MultiGzDecoder::new(file).take(MAX_TAR_STREAM_BYTES + 1),
    ))
}

/// Consume padding and verify the gzip trailer, including when tar stops at a zero header.
pub(crate) fn finish_tar(mut reader: io::Take<MultiGzDecoder<File>>) -> Result<()> {
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if buffer[..count].iter().any(|&byte| byte != 0) {
            return Err(RipuhError::Validation(
                "unexpected data after tar end marker".into(),
            ));
        }
    }
    if reader.limit() == 0 {
        return Err(RipuhError::Validation(
            "artifact exceeds decompressed tar stream limit".into(),
        ));
    }
    Ok(())
}

/// For ordinary input only, accept the conventional `tar -C dir ... .` root
/// directory and leading `./`. Never resolve parent traversal or rewrite separators.
pub(crate) fn preparation_path(bytes: &[u8], directory: bool) -> Result<Option<String>> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| RipuhError::Validation("upload archive paths must be UTF-8".into()))?;
    let mut text = text;
    while let Some(rest) = text.strip_prefix("./") {
        text = rest;
    }
    if directory && (text == "." || (text.is_empty() && !bytes.is_empty())) {
        return Ok(None);
    }
    if directory {
        text = text.strip_suffix('/').unwrap_or(text);
    }
    if text.len() > 2048 || text.split('/').count() > 64 {
        return Err(RipuhError::Validation(
            "upload path exceeds supported depth or length".into(),
        ));
    }
    if text.is_empty()
        || text.contains(['\\', ':'])
        || text.chars().any(char::is_control)
        || text
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(RipuhError::Validation(format!(
            "unsafe archive member path '{text}'"
        )));
    }
    Ok(Some(text.to_owned()))
}

pub(crate) fn scan_archive(
    path: &Path,
    runtime: Option<&str>,
    preparation: bool,
) -> Result<ArchiveScan> {
    let mut archive = bounded_tar(path)?;
    let mut members = 0_usize;
    let mut total = 0_u64;
    let mut tree = HashMap::new();
    let mut root_seen = false;
    let mut manifest = None;
    let mut windows_paths = WindowsArchivePaths::default();
    for item in archive.entries().map_err(RipuhError::PlainIo)? {
        let mut entry = item.map_err(RipuhError::PlainIo)?;
        members += 1;
        if members > MAX_ARCHIVE_MEMBERS {
            return Err(RipuhError::Validation(
                "artifact contains too many archive members".into(),
            ));
        }
        let kind = entry.header().entry_type().as_byte();
        let directory = kind == b'5';
        let raw = entry.path_bytes();
        if raw.len() > 2048 {
            return Err(RipuhError::Validation(
                "artifact path exceeds supported length".into(),
            ));
        }
        let member_path = if preparation {
            match preparation_path(&raw, directory)? {
                Some(name) => std::path::PathBuf::from(name),
                None => {
                    if root_seen || entry.size() != 0 {
                        return Err(RipuhError::Validation(
                            "invalid or duplicate archive root directory".into(),
                        ));
                    }
                    root_seen = true;
                    continue;
                }
            }
        } else {
            if runtime.is_some_and(|value| value.starts_with("windows-")) {
                windows_paths.insert(&raw, directory)?;
            }
            let relative = entry.path().map_err(RipuhError::PlainIo)?.into_owned();
            validate_archive_path(&relative)?;
            relative
        };
        validate_entry_type(kind, &member_path)?;
        if member_path.components().count() > 64 {
            return Err(RipuhError::Validation(
                "artifact path exceeds supported depth or length".into(),
            ));
        }
        if tree.insert(member_path.clone(), directory).is_some() {
            return Err(RipuhError::Validation(format!(
                "artifact contains duplicate member '{}'",
                member_path.display()
            )));
        }
        let size = entry.size();
        if directory && size != 0 {
            return Err(RipuhError::Validation(
                "artifact directory contains data".into(),
            ));
        }
        total = total
            .checked_add(size)
            .ok_or_else(|| RipuhError::Validation("artifact uncompressed size overflow".into()))?;
        if total > MAX_UNCOMPRESSED_BYTES {
            return Err(RipuhError::Validation(
                "artifact exceeds uncompressed size limit".into(),
            ));
        }
        if member_path == Path::new("artifact.json") {
            manifest = Some(read_manifest_entry(
                &mut entry,
                kind,
                size,
                manifest.is_some(),
            )?);
        } else if io::copy(&mut entry, &mut io::sink())? != size {
            return Err(RipuhError::Validation("truncated archive member".into()));
        }
    }
    for member in tree.keys() {
        for parent in member
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            if tree.get(parent) == Some(&false) {
                return Err(RipuhError::Validation(
                    "artifact file/directory collision".into(),
                ));
            }
        }
    }
    finish_tar(archive.into_inner())?;
    Ok(ArchiveScan {
        manifest,
        total,
        members,
    })
}

fn validate_entry_type(kind: u8, path: &Path) -> Result<()> {
    if kind == 0 || kind == b'0' || kind == b'5' {
        return Ok(());
    }
    Err(RipuhError::Validation(format!(
        "artifact member '{}' uses unsupported/special tar entry type {kind:?}; links and special files are forbidden",
        path.display()
    )))
}

fn read_manifest_entry<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    kind: u8,
    size: u64,
    already_seen: bool,
) -> Result<ArtifactManifest> {
    if kind == b'5' {
        return Err(RipuhError::Validation(
            "artifact.json must be a regular file".to_owned(),
        ));
    }
    if already_seen {
        return Err(RipuhError::Validation(
            "artifact contains duplicate artifact.json".to_owned(),
        ));
    }
    if size > 64 * 1024 {
        return Err(RipuhError::Validation(
            "artifact.json is unexpectedly large".to_owned(),
        ));
    }

    let mut text = String::new();
    entry
        .read_to_string(&mut text)
        .map_err(RipuhError::PlainIo)?;
    if text.len() as u64 != size {
        return Err(RipuhError::Validation("truncated artifact.json".into()));
    }
    serde_json::from_str(&text)
        .map_err(|error| RipuhError::Validation(format!("invalid artifact.json: {error}")))
}

pub fn extract_artifact(path: &Path, destination: &Path) -> Result<()> {
    if destination.exists() {
        return Err(RipuhError::Validation(format!(
            "staging destination already exists: {}",
            destination.display()
        )));
    }
    fs::create_dir_all(destination).map_err(|error| io_error(destination, error))?;
    set_mode(destination, 0o755)?;

    let result = extract_artifact_inner(path, destination);
    if result.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    result
}

fn extract_artifact_inner(path: &Path, destination: &Path) -> Result<()> {
    let file = File::open(path).map_err(|error| io_error(path, error))?;
    let decoder = MultiGzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    for item in archive.entries().map_err(RipuhError::PlainIo)? {
        let mut entry = item.map_err(RipuhError::PlainIo)?;
        #[cfg(windows)]
        validate_windows_archive_path(&entry.path_bytes(), entry.header().entry_type().is_dir())?;
        let relative = entry.path().map_err(RipuhError::PlainIo)?.into_owned();
        validate_archive_path(&relative)?;

        let kind = entry.header().entry_type().as_byte();
        validate_entry_type(kind, &relative)?;
        let target = destination.join(&relative);

        if kind == b'5' {
            create_release_directories(destination, &target)?;
            continue;
        }

        if let Some(parent) = target.parent() {
            create_release_directories(destination, parent)?;
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| io_error(&target, error))?;
        io::copy(&mut entry, &mut output).map_err(|error| io_error(&target, error))?;

        let source_mode = entry.header().mode().unwrap_or(0o644);
        let target_mode = if source_mode & 0o111 != 0 {
            0o755
        } else {
            0o644
        };
        set_mode(&target, target_mode)?;
    }
    Ok(())
}

// The updater may inherit UMask=0077. Explicitly grant traversal/read on every
// directory inside the staged release, including implicit parents of files.
// On Windows set_mode is a no-op; NTFS inheritance provides the equivalent ACL.
fn create_release_directories(root: &Path, directory: &Path) -> Result<()> {
    fs::create_dir_all(directory).map_err(|error| io_error(directory, error))?;
    for path in directory.ancestors().take_while(|path| *path != root) {
        set_mode(path, 0o755)?;
    }
    Ok(())
}

fn validate_manifest(
    manifest: &ArtifactManifest,
    expected: &ArtifactName,
    runtime: &str,
) -> Result<()> {
    if manifest.schema != 1 {
        return Err(RipuhError::Validation(format!(
            "unsupported artifact schema {}",
            manifest.schema
        )));
    }
    if manifest.application != expected.app.as_str() {
        return Err(RipuhError::Validation(format!(
            "artifact manifest application '{}' does not match filename '{}'",
            manifest.application, expected.app
        )));
    }
    if manifest.version != expected.release.as_str() {
        return Err(RipuhError::Validation(format!(
            "artifact manifest version '{}' does not match filename '{}'",
            manifest.version, expected.release
        )));
    }
    if manifest.runtime != expected.runtime {
        return Err(RipuhError::Validation(format!(
            "artifact manifest runtime '{}' does not match filename '{}'",
            manifest.runtime, expected.runtime
        )));
    }
    if manifest.configuration.trim().is_empty() || manifest.created_utc.trim().is_empty() {
        return Err(RipuhError::Validation(
            "artifact manifest configuration and createdUtc are required".to_owned(),
        ));
    }

    if expected.runtime != runtime {
        return Err(RipuhError::Validation(format!(
            "artifact runtime '{}' does not match target runtime '{runtime}'",
            expected.runtime
        )));
    }
    Ok(())
}

pub fn host_runtime() -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}-{arch}", std::env::consts::OS)
}

/// Validate the original tar name before Path normalizes separators or dots.
fn validate_windows_archive_path(bytes: &[u8], directory: bool) -> Result<&str> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| RipuhError::Validation("Windows artifact paths must be UTF-8".into()))?;
    let text = if directory {
        text.strip_suffix('/').unwrap_or(text)
    } else {
        text
    };
    if text.len() > 2048 || text.split('/').count() > 64 {
        return Err(RipuhError::Validation(
            "Windows artifact path exceeds supported depth or length".into(),
        ));
    }
    for part in text.split('/') {
        super::activation::validate_component(part)?;
    }
    Ok(text)
}

#[derive(Default)]
struct WindowsArchivePaths {
    // Track implicit parent directories as well: Foo/a and foo/b alias on NTFS.
    spellings: HashMap<String, String>,
    entries: HashSet<String>,
}

impl WindowsArchivePaths {
    fn insert(&mut self, bytes: &[u8], directory: bool) -> Result<()> {
        let text = validate_windows_archive_path(bytes, directory)?;
        let mut prefix = String::new();
        for part in text.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let key = prefix.to_ascii_lowercase();
            let original = self.spellings.entry(key).or_insert_with(|| prefix.clone());
            if *original != prefix {
                return Err(RipuhError::Validation(format!(
                    "Windows archive case alias: '{prefix}' and '{original}'"
                )));
            }
        }
        if !self.entries.insert(prefix.clone()) {
            return Err(RipuhError::Validation(format!(
                "duplicate Windows archive member '{prefix}'"
            )));
        }
        Ok(())
    }
}

fn validate_archive_path(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(RipuhError::Validation(format!(
            "unsafe archive member path '{}'",
            path.display()
        )));
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(RipuhError::Validation(format!(
                "unsafe archive member path '{}'",
                path.display()
            )));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| io_error(path, error))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod windows_path_tests {
    use super::WindowsArchivePaths;

    #[test]
    fn rejects_windows_aliases_and_unsafe_raw_tar_paths() {
        for name in [
            "../x", "a/../x", "./x", "a//x", "a\\x", "C:/x", "x:stream", "NUL.txt", "COM1", "a.",
            "a ", "/x",
        ] {
            assert!(
                WindowsArchivePaths::default()
                    .insert(name.as_bytes(), false)
                    .is_err(),
                "{name}"
            );
        }
        let mut paths = WindowsArchivePaths::default();
        paths.insert(b"Bin/", true).unwrap();
        paths.insert(b"Bin/App.exe", false).unwrap();
        assert!(paths.insert(b"bin/Other.exe", false).is_err());
        assert!(paths.insert(b"Bin/App.exe", false).is_err());
    }
}
