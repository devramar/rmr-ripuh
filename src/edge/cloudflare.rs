//! Locally managed Cloudflare connector. E1d installs an empty, deny-by-default
//! tunnel; route generation and transactional activation follow in E1e.

use super::manager::edge_lock;
use super::module_state::{is_installed, require, write_marker};
use super::selection::persist_selection;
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

fn empty_config(tunnel: Uuid) -> String {
    format!("# RIPUH-managed; do not edit.\ntunnel: {tunnel}\ncredentials-file: /run/credentials/{CLOUDFLARE_SERVICE}/tunnel.json\ningress:\n  - service: http_status:404\n")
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
        return Err(RipuhError::Validation("another edge provider is selected; switching is not implemented".into()));
    }
    if !EdgeRouteRegistry::new(paths.clone()).list()?.is_empty() {
        return Err(RipuhError::Validation("Cloudflare route activation is not implemented until E1e; review retained routes first".into()));
    }
    let dir = directory(paths);
    let unit = cloudflare_unit(paths);
    let config = empty_config(credentials.tunnel_id);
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
        write_marker(paths, "cloudflare")
    })();
    if activation.is_err() && !was_installed {
        let _ = runner.run(&CommandSpec::new("systemctl").args(["disable", "--now", CLOUDFLARE_SERVICE]));
    }
    activation
}

pub struct CloudflareProvider<'a, R: CommandRunner> { runner: &'a R, paths: RipuhPaths }
impl<'a, R: CommandRunner> CloudflareProvider<'a, R> {
    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self { Self { runner, paths } }
}
fn no_certificates() -> RipuhError {
    RipuhError::Validation("Cloudflare manages public TLS; local certificate operations are not supported".into())
}
fn no_routes_yet() -> RipuhError {
    RipuhError::Message("Cloudflare route activation is scheduled for E1e".into())
}
impl<R: CommandRunner> EdgeProvider for CloudflareProvider<'_, R> {
    fn status(&self) -> Result<EdgeProviderStatus> {
        let installed = is_installed(&self.paths, "cloudflare");
        let active = installed && self.runner.run(&CommandSpec::new("systemctl").args(["is-active", "--quiet", CLOUDFLARE_SERVICE])).is_ok_and(|o| o.is_success());
        Ok(EdgeProviderStatus { installed, active, local_tls_installed: false })
    }
    fn require_available(&self) -> Result<()> { require(&self.paths, "cloudflare") }
    fn validate_route(&self, _route: &EdgeRoute) -> Result<()> { Err(no_routes_yet()) }
    fn apply(&self, _routes: &[EdgeRoute]) -> Result<()> { Err(no_routes_yet()) }
    fn test(&self) -> Result<()> { self.require_available()?; validate_config(self.runner, &self.paths) }
    fn reload(&self) -> Result<()> { self.test()?; checked(self.runner, CommandSpec::new("systemctl").args(["restart", CLOUDFLARE_SERVICE])) }
    fn require_certificate_management(&self) -> Result<()> { Err(no_certificates()) }
    fn needs_certificate(&self, _route: &EdgeRoute) -> bool { false }
    fn issue_certificate(&self, _route: &EdgeRoute) -> Result<()> { Err(no_certificates()) }
    fn renew_certificates(&self, _dry_run: bool) -> Result<()> { Err(no_certificates()) }
}
