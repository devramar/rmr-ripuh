//! Locally managed Cloudflare connector, credential isolation and generated ingress.

use super::manager::edge_lock;
use super::module_state::{is_installed, require, write_marker};
use super::selection::{finish_attach, persist_selection, routes_detached, validate_retained_routes};
use super::{EdgeProvider, EdgeProviderKind, EdgeProviderStatus, EdgeRoute, EdgeRouteRegistry, load_provider_selection};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::platform::{AptPackageManager, PackageManager};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::{Path, PathBuf}};
use uuid::Uuid;

pub const CLOUDFLARE_SERVICE: &str = "ripuh-cloudflared.service";
const CLOUDFLARED: &str = "/usr/bin/cloudflared";
const MAX_CREDENTIALS: usize = 16 * 1024;

/// No Debug implementation: the tunnel secret must never enter diagnostics.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct TunnelCredentials {
    account_tag: String,
    tunnel_secret: String,
    #[serde(rename = "TunnelID")]
    tunnel_id: Uuid,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    endpoint: String,
}

fn invalid_credentials() -> RipuhError {
    RipuhError::Validation("expected locally managed tunnel JSON (AccountTag, TunnelID, TunnelSecret); no account certificate, token or custom endpoint".into())
}

fn parse_credentials(bytes: &[u8]) -> Result<TunnelCredentials> {
    if bytes.len() > MAX_CREDENTIALS { return Err(invalid_credentials()); }
    let value: TunnelCredentials = serde_json::from_slice(bytes).map_err(|_| invalid_credentials())?;
    let secret = value.tunnel_secret.as_bytes();
    // Cloudflare encodes the binary secret with standard base64. Accept padded
    // credentials representing at least 32 bytes, not arbitrary token strings.
    let padding = secret.iter().rev().take_while(|b| **b == b'=').count();
    let valid_secret = (44..=344).contains(&secret.len()) && secret.chunks_exact(4).remainder().is_empty()
        && padding <= 2 && secret.len() / 4 * 3 - padding >= 32
        && secret[..secret.len().saturating_sub(padding)].iter().all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'+' | b'/'));
    if value.account_tag.len() != 32 || !value.account_tag.bytes().all(|b| b.is_ascii_hexdigit())
        || value.tunnel_id.is_nil() || !valid_secret || !value.endpoint.is_empty() {
        return Err(invalid_credentials());
    }
    Ok(value)
}

/// Read a bounded snapshot of an operator-selected regular file. In particular,
/// do not follow a symlink or block on a FIFO in an elevated command.
pub fn read_tunnel_credentials(path: &Path) -> Result<Vec<u8>> {
    if !fs::symlink_metadata(path).map_err(|e| io_error(path, e))?.is_file() {
        return Err(invalid_credentials());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|e| io_error(path, e))?;
    if !file.metadata().map_err(|e| io_error(path, e))?.is_file() { return Err(invalid_credentials()); }
    let mut bytes = Vec::new();
    file.take((MAX_CREDENTIALS + 1) as u64).read_to_end(&mut bytes).map_err(|e| io_error(path, e))?;
    let credentials = parse_credentials(&bytes)?;
    serde_json::to_vec(&credentials).map_err(|_| invalid_credentials())
}

fn directory(paths: &RipuhPaths) -> PathBuf { paths.edge_dir.join("cloudflare") }
fn credentials_path(paths: &RipuhPaths) -> PathBuf { directory(paths).join("credentials.json") }
fn config_path(paths: &RipuhPaths) -> PathBuf { directory(paths).join("config.yml") }
fn unit_path(paths: &RipuhPaths) -> PathBuf { paths.systemd_unit_dir.join(CLOUDFLARE_SERVICE) }

/// systemd materializes a private, read-only copy for the dynamic service user.
/// The persistent credential stays root-owned and mode 0600.
pub fn cloudflare_unit(paths: &RipuhPaths) -> String {
    format!("[Unit]\nDescription=RIPUH Cloudflare Tunnel\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=notify\nDynamicUser=yes\nUser=ripuh-cloudflared\nLoadCredential=tunnel.json:{}\nExecStart={CLOUDFLARED} tunnel --config {} --no-autoupdate run\nRestart=on-failure\nRestartSec=5s\nTimeoutStartSec=60s\nNoNewPrivileges=yes\nPrivateTmp=yes\nProtectSystem=strict\nProtectHome=yes\nUMask=0077\n\n[Install]\nWantedBy=multi-user.target\n", credentials_path(paths).display(), config_path(paths).display())
}

fn render_config(tunnel: Uuid, routes: &[EdgeRoute]) -> Result<String> {
    let mut config = format!("# RIPUH-managed; do not edit.\ntunnel: {tunnel}\ncredentials-file: /run/credentials/{CLOUDFLARE_SERVICE}/tunnel.json\ningress:\n");
    for route in routes {
        // Normalisation restricts these fields to literal DNS names and HTTP loopback
        // origins. Quoting also prevents YAML scalar reinterpretation.
        let route = EdgeRoute::validate(route.to_raw())?;
        config.push_str(&format!("  - hostname: '{}'\n    service: '{}'\n", route.host, route.upstream));
    }
    config.push_str("  - service: http_status:404\n");
    Ok(config)
}

fn existing_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {
            check_owned(&meta)?;
            Ok(Some(fs::read(path).map_err(|e| io_error(path, e))?))
        }
        Ok(_) => Err(RipuhError::Validation(format!("refusing non-regular Cloudflare state: {}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(path, e)),
    }
}

#[cfg(unix)]
fn check_owned(meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    // Production calls run as root; isolated tests own their fixtures.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
        return Err(RipuhError::Validation("Cloudflare state must be administrator-owned and not writable by other identities".into()));
    }
    Ok(())
}
#[cfg(not(unix))]
fn check_owned(_meta: &fs::Metadata) -> Result<()> { Ok(()) }

#[cfg(unix)]
fn ensure_public_directory(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|e| io_error(path, e))
}
#[cfg(not(unix))]
fn ensure_public_directory(_path: &Path) -> Result<()> { Ok(()) }

fn checked<R: CommandRunner>(runner: &R, spec: CommandSpec) -> Result<()> {
    runner.run(&spec)?.ensure_success(&spec)?;
    Ok(())
}

fn validate_config<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<()> {
    checked(runner, CommandSpec::new(CLOUDFLARED).args(["tunnel", "--config"]).arg(config_path(paths)).args(["ingress", "validate"]))
}

/// Install only into an unassigned host, or repair the exact same owned tunnel.
/// The operator configures a trusted signed apt repository beforehand. No account
/// management credentials, external DNS changes or distro service adoption occur.
pub fn install_cloudflare<R: CommandRunner>(runner: &R, paths: &RipuhPaths, bytes: &[u8]) -> Result<()> {
    EdgeProviderKind::Cloudflare.require_supported(paths.platform)?;
    let credentials = parse_credentials(bytes)?;
    let bytes = serde_json::to_vec(&credentials).map_err(|_| invalid_credentials())?;
    let _lock = edge_lock(paths)?;
    let selected = load_provider_selection(paths)?;
    if !matches!(selected, EdgeProviderKind::None | EdgeProviderKind::Cloudflare) {
        return Err(RipuhError::Validation("another edge provider is selected; unplug it first".into()));
    }
    let routes = EdgeRouteRegistry::new(paths.clone()).list()?;
    if selected == EdgeProviderKind::None && !routes.is_empty() && !routes_detached(paths)? {
        return Err(RipuhError::Validation("unassigned routes require operator review before installing Cloudflare".into()));
    }
    validate_retained_routes(paths, &routes)?;
    let dir = directory(paths);
    let unit = cloudflare_unit(paths);
    let config = render_config(credentials.tunnel_id, &routes)?;
    // Never adopt existing state or overwrite an independently created unit.
    if selected == EdgeProviderKind::None && (fs::symlink_metadata(&dir).is_ok() || fs::symlink_metadata(unit_path(paths)).is_ok()) {
        return Err(RipuhError::Validation("unowned Cloudflare state or service unit exists; review it before installation".into()));
    }
    if let Ok(meta) = fs::symlink_metadata(&dir) {
        if !meta.is_dir() { return Err(RipuhError::Validation("Cloudflare state directory is not a real directory".into())); }
        check_owned(&meta)?;
    }
    for (path, desired) in [(unit_path(paths), unit.as_bytes()), (config_path(paths), config.as_bytes()), (credentials_path(paths), bytes.as_slice())] {
        if existing_bytes(&path)?.is_some_and(|old| old.as_slice() != desired) {
            return Err(RipuhError::Validation("existing Cloudflare unit, configuration or credential differs; refusing overwrite or credential rotation".into()));
        }
    }
    if !unit_path(paths).exists() {
        // DynamicUser would reuse a matching static identity; do not adopt one.
        for database in ["passwd", "group"] {
            let spec = CommandSpec::new("getent").args([database, "ripuh-cloudflared"]);
            if runner.run(&spec)?.code != Some(2) {
                return Err(RipuhError::Validation("Cloudflare service identity already exists or could not be checked".into()));
            }
        }
        let spec = CommandSpec::new("systemctl").args(["cat", CLOUDFLARE_SERVICE]);
        if runner.run(&spec)?.is_success() {
            return Err(RipuhError::Validation("a foreign Cloudflare service unit exists; refusing to shadow it".into()));
        }
    }
    let packages = AptPackageManager::new(runner);
    packages.update()?;
    packages.install(&["cloudflared"])?;
    checked(runner, CommandSpec::new(CLOUDFLARED).arg("--version"))?;
    // Reserve ownership before creating any files; a failed native activation is
    // explicitly a pending selection, not an installed module.
    persist_selection(paths, EdgeProviderKind::Cloudflare)?;
    fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?;
    ensure_public_directory(&dir)?;
    write_atomic(&credentials_path(paths), &bytes, 0o600)?;
    write_atomic(&config_path(paths), config.as_bytes(), 0o644)?;
    validate_config(runner, paths)?;
    write_atomic(&unit_path(paths), unit.as_bytes(), 0o644)?;
    checked(runner, CommandSpec::new("systemctl").arg("daemon-reload"))?;
    let was_installed = is_installed(paths, "cloudflare");
    let activation = (|| -> Result<()> {
        checked(runner, CommandSpec::new("systemctl").args(["enable", "--now", CLOUDFLARE_SERVICE]))?;
        checked(runner, CommandSpec::new("systemctl").args(["is-active", "--quiet", CLOUDFLARE_SERVICE]))?;
        write_marker(paths, "cloudflare")?;
        finish_attach(paths)
    })();
    if activation.is_err() && !was_installed {
        let _ = runner.run(&CommandSpec::new("systemctl").args(["disable", "--now", CLOUDFLARE_SERVICE]));
    }
    activation
}

pub struct CloudflareProvider<'a, R: CommandRunner> { runner: &'a R, paths: RipuhPaths }
impl<'a, R: CommandRunner> CloudflareProvider<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self { Self { runner, paths } }
    fn restart_connector(&self) -> Result<()> {
        checked(self.runner, CommandSpec::new("systemctl").args(["restart", CLOUDFLARE_SERVICE]))?;
        checked(self.runner, CommandSpec::new("systemctl").args(["is-active", "--quiet", CLOUDFLARE_SERVICE]))
    }
}
fn no_certificates() -> RipuhError {
    RipuhError::Validation("Cloudflare manages public TLS; local certificate operations are not supported".into())
}
impl<R: CommandRunner> EdgeProvider for CloudflareProvider<'_, R> {
    fn status(&self) -> Result<EdgeProviderStatus> {
        let installed = is_installed(&self.paths, "cloudflare");
        let active = installed && self.runner.run(&CommandSpec::new("systemctl").args(["is-active", "--quiet", CLOUDFLARE_SERVICE])).is_ok_and(|o| o.is_success());
        Ok(EdgeProviderStatus { installed, active, local_tls_installed: false })
    }
    fn require_available(&self) -> Result<()> { require(&self.paths, "cloudflare") }
    fn validate_route(&self, route: &EdgeRoute) -> Result<()> {
        EdgeRoute::validate(route.to_raw())?;
        Ok(()) // Both route TLS modes use Cloudflare-managed public TLS.
    }
    fn apply(&self, routes: &[EdgeRoute]) -> Result<()> {
        self.require_available()?;
        validate_retained_routes(&self.paths, routes)?;
        let secret = existing_bytes(&credentials_path(&self.paths))?.ok_or_else(invalid_credentials)?;
        let credentials = parse_credentials(&secret)?;
        let desired = render_config(credentials.tunnel_id, routes)?;
        let path = config_path(&self.paths);
        let previous = existing_bytes(&path)?.ok_or_else(|| RipuhError::Validation("missing Cloudflare configuration".into()))?;
        if !previous.starts_with(b"# RIPUH-managed; do not edit.\n") {
            return Err(RipuhError::Validation("refusing to overwrite foreign Cloudflare configuration".into()));
        }
        let candidate = directory(&self.paths).join(format!(".candidate-{}.yml", Uuid::new_v4()));
        write_atomic(&candidate, desired.as_bytes(), 0o600)?;
        let validation = checked(self.runner, CommandSpec::new(CLOUDFLARED).args(["tunnel", "--config"]).arg(&candidate).args(["ingress", "validate"]));
        let cleanup = fs::remove_file(&candidate).map_err(|e| io_error(&candidate, e));
        validation?;
        cleanup?;
        if previous.as_slice() == desired.as_bytes() { return Ok(()); }
        write_atomic(&path, desired.as_bytes(), 0o644)?;
        if let Err(error) = self.restart_connector() {
            let recovery = write_atomic(&path, &previous, 0o644).and_then(|_| self.restart_connector());
            if let Err(recovery) = recovery {
                return Err(RipuhError::Message(format!("Cloudflare activation failed: {error}; restoration failed: {recovery}")));
            }
            return Err(error);
        }
        Ok(())
    }
    fn test(&self) -> Result<()> { self.require_available()?; validate_config(self.runner, &self.paths) }
    fn reload(&self) -> Result<()> { self.test()?; self.restart_connector() }
    fn require_certificate_management(&self) -> Result<()> { Err(no_certificates()) }
    fn needs_certificate(&self, _route: &EdgeRoute) -> bool { false }
    fn issue_certificate(&self, _route: &EdgeRoute) -> Result<()> { Err(no_certificates()) }
    fn renew_certificates(&self, _dry_run: bool) -> Result<()> { Err(no_certificates()) }
}

/// Read-only diagnostic: compare generated state and check credential metadata.
/// Non-root callers need not (and must not) gain access to the tunnel secret.
#[cfg(unix)]
pub(crate) fn diagnose_cloudflare(paths: &RipuhPaths) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let owner = if paths.config_root == Path::new("/etc/ripuh") { 0 } else { unsafe { libc::geteuid() } };
    let dir = directory(paths);
    let meta = fs::symlink_metadata(&dir).map_err(|e| io_error(&dir, e))?;
    if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o022 != 0 {
        return Err(RipuhError::Validation("unsafe Cloudflare state directory".into()));
    }
    for (path, mode) in [(credentials_path(paths), 0o600), (config_path(paths), 0o644), (unit_path(paths), 0o644)] {
        let meta = fs::symlink_metadata(&path).map_err(|e| io_error(&path, e))?;
        if !meta.is_file() || meta.uid() != owner || meta.mode() & 0o7777 != mode {
            return Err(RipuhError::Validation(format!("unsafe Cloudflare file ownership or mode: {}", path.display())));
        }
    }
    let unit = fs::read_to_string(unit_path(paths)).map_err(|e| io_error(unit_path(paths), e))?;
    if unit != cloudflare_unit(paths) {
        return Err(RipuhError::Validation("Cloudflare unit differs from RIPUH configuration".into()));
    }
    let config = fs::read_to_string(config_path(paths)).map_err(|e| io_error(config_path(paths), e))?;
    let tunnel = config.lines().nth(1).and_then(|line| line.strip_prefix("tunnel: "))
        .and_then(|value| Uuid::parse_str(value).ok()).filter(|id| !id.is_nil())
        .ok_or_else(|| RipuhError::Validation("invalid generated Cloudflare tunnel identifier".into()))?;
    let routes = EdgeRouteRegistry::new(paths.clone()).list()?;
    validate_retained_routes(paths, &routes)?;
    if config != render_config(tunnel, &routes)? {
        return Err(RipuhError::Validation("Cloudflare ingress differs from saved routes".into()));
    }
    if unsafe { libc::geteuid() } == owner {
        let bytes = read_tunnel_credentials(&credentials_path(paths))?;
        if parse_credentials(&bytes)?.tunnel_id != tunnel {
            return Err(RipuhError::Validation("Cloudflare credential does not match generated tunnel identifier".into()));
        }
        Ok(true)
    } else {
        Ok(false)
    }
}

#[cfg(not(unix))]
pub(crate) fn diagnose_cloudflare(_paths: &RipuhPaths) -> Result<bool> {
    Err(RipuhError::UnsupportedPlatform("Cloudflare diagnostics require Linux".into()))
}

/// Remove only the exact RIPUH unit and its known files. Do not touch account DNS,
/// independently managed connectors, or the apt package.
pub(crate) fn unplug_cloudflare<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<()> {
    let dir = directory(paths);
    let unit = unit_path(paths);
    let stored_unit = existing_bytes(&unit)?;
    if stored_unit.as_ref().is_some_and(|bytes| bytes.as_slice() != cloudflare_unit(paths).as_bytes()) {
        return Err(RipuhError::Validation("refusing to remove a foreign Cloudflare unit".into()));
    }
    if let Ok(meta) = fs::symlink_metadata(&dir) {
        if !meta.is_dir() { return Err(RipuhError::Validation("Cloudflare state directory is not a real directory".into())); }
        check_owned(&meta)?;
        for entry in fs::read_dir(&dir).map_err(|e| io_error(&dir, e))? {
            let entry = entry.map_err(|e| io_error(&dir, e))?;
            if !matches!(entry.file_name().to_str(), Some("config.yml" | "credentials.json")) {
                return Err(RipuhError::Validation("unexpected file in Cloudflare state; review before uninstall".into()));
            }
            let _ = existing_bytes(&entry.path())?;
        }
    }
    if existing_bytes(&config_path(paths))?.is_some_and(|bytes| !bytes.starts_with(b"# RIPUH-managed; do not edit.\n")) {
        return Err(RipuhError::Validation("refusing to remove a foreign Cloudflare config".into()));
    }
    if stored_unit.is_some() {
        checked(runner, CommandSpec::new("systemctl").args(["disable", "--now", CLOUDFLARE_SERVICE]))?;
        super::detach::remove_file(&unit)?;
    } else {
        // An interrupted uninstall may already have removed its unit; never stop an
        // unowned unit from another systemd search path.
        let spec = CommandSpec::new("systemctl").args(["is-active", "--quiet", CLOUDFLARE_SERVICE]);
        let output = runner.run(&spec)?;
        if !matches!(output.code, Some(3 | 4)) {
            return Err(RipuhError::Validation("cannot establish that the missing RIPUH connector unit is inactive".into()));
        }
    }
    checked(runner, CommandSpec::new("systemctl").arg("daemon-reload"))?;
    super::detach::remove_file(&config_path(paths))?;
    super::detach::remove_file(&credentials_path(paths))?;
    match fs::remove_dir(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(&dir, e)),
    }
}
