//! Host-wide provider selection. Legacy markers are read without mutating the host;
//! privileged installation persists the inferred selection under the edge lock.

use super::module_state::ModuleMarker;
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::platform::HostPlatform;
use crate::util::atomic_file::write_atomic;
use serde::{Deserialize, Serialize};
use std::{fmt, fs, path::Path};

/// Reserved provider identities are part of the configuration schema, not a promise
/// that the corresponding implementation is available on this host.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeProviderKind {
    None,
    Nginx,
    Cloudflare,
    Caddy,
}

impl fmt::Display for EdgeProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "none",
            Self::Nginx => "nginx",
            Self::Cloudflare => "cloudflare",
            Self::Caddy => "caddy",
        })
    }
}

impl EdgeProviderKind {
    /// Parse an explicit provider name for uninstall without accepting arbitrary commands.
    pub fn parse_installed(value: &str) -> Result<Self> {
        match value {
            "nginx" => Ok(Self::Nginx),
            "cloudflare" => Ok(Self::Cloudflare),
            "caddy" => Ok(Self::Caddy),
            _ => Err(RipuhError::Validation(format!("unknown edge provider '{value}'"))),
        }
    }

    /// Linux supports Nginx and Cloudflare. Never silently fall back to another provider.
    pub fn require_supported(self, platform: HostPlatform) -> Result<()> {
        match (self, platform) {
            (Self::None, _) | (Self::Nginx | Self::Cloudflare, HostPlatform::Linux) => Ok(()),
            _ => Err(RipuhError::UnsupportedPlatform(format!(
                "edge provider '{self}' is not implemented on {platform}"
            ))),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderConfig {
    schema: u32,
    provider: EdgeProviderKind,
}

/// Distinguish absence from a malformed or unreadable trusted state file.
fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(RipuhError::Validation(format!(
            "edge state must be a regular file: {}", path.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(io_error(path, err)),
    }
}

/// Read the selected provider, falling back only when the selection file is absent.
/// Legacy module markers remain installation evidence, not independent selections.
pub fn load_provider_selection(paths: &RipuhPaths) -> Result<EdgeProviderKind> {
    let path = paths.edge_dir.join("provider.toml");
    let nginx_path = paths.module_marker("nginx");
    let nginx = present(&nginx_path)?;
    if nginx {
        let marker: ModuleMarker = toml::from_str(&fs::read_to_string(&nginx_path)
            .map_err(|err| io_error(&nginx_path, err))?)?;
        if marker.schema != 1 || marker.name != "nginx" {
            return Err(RipuhError::Validation("invalid legacy Nginx module marker".into()));
        }
    }
    let cloudflare_path = paths.module_marker("cloudflare");
    let cloudflare = present(&cloudflare_path)?;
    if cloudflare {
        let marker: ModuleMarker = toml::from_str(&fs::read_to_string(&cloudflare_path)
            .map_err(|err| io_error(&cloudflare_path, err))?)?;
        if marker.schema != 1 || marker.name != "cloudflare" {
            return Err(RipuhError::Validation("invalid Cloudflare module marker".into()));
        }
    }
    // The auto-TLS file is root-only and contains account settings. Do not read it
    // during unprivileged status; the certificate backend validates its contents.
    let auto_tls = present(&paths.module_marker("auto-tls"))?;
    if auto_tls && !nginx {
        return Err(RipuhError::Validation("auto-tls marker requires the Nginx module".into()));
    }
    let selected = if present(&path)? {
        let config: ProviderConfig = toml::from_str(&fs::read_to_string(&path)
            .map_err(|err| io_error(&path, err))?)?;
        if config.schema != 1 {
            return Err(RipuhError::Validation(format!(
                "unsupported edge provider schema {}", config.schema
            )));
        }
        config.provider
    } else if nginx {
        EdgeProviderKind::Nginx
    } else {
        EdgeProviderKind::None
    };
    if nginx && selected != EdgeProviderKind::Nginx {
        return Err(RipuhError::Validation(format!(
            "edge provider '{selected}' conflicts with the installed Nginx module; no implicit switch is permitted"
        )));
    }
    if cloudflare && selected != EdgeProviderKind::Cloudflare {
        return Err(RipuhError::Validation("Cloudflare module marker requires an explicit matching provider selection".into()));
    }
    Ok(selected)
}

/// Caller holds the host-wide edge lock. A failed install may leave an explicitly
/// selected but uninstalled provider, which can be repaired without changing selection.
pub(crate) fn persist_selection(paths: &RipuhPaths, provider: EdgeProviderKind) -> Result<()> {
    let config = ProviderConfig { schema: 1, provider };
    write_atomic(&paths.edge_dir.join("provider.toml"), toml::to_string_pretty(&config)?.as_bytes(), 0o644)
}

/// An explicit unplug authorises restoring the saved desired routes on a later install.
/// Orphaned routes on an uninitialised host still require operator review.
pub(crate) fn routes_detached(paths: &RipuhPaths) -> Result<bool> {
    let path = paths.edge_dir.join("detached-routes");
    if !present(&path)? { return Ok(false); }
    if fs::read(&path).map_err(|e| io_error(&path, e))? != b"1\n" {
        return Err(RipuhError::Validation("invalid detached routes marker".into()));
    }
    Ok(true)
}

pub(crate) fn finish_detach(paths: &RipuhPaths) -> Result<()> {
    write_atomic(&paths.edge_dir.join("detached-routes"), b"1\n", 0o644)?;
    persist_selection(paths, EdgeProviderKind::None)
}

pub(crate) fn finish_attach(paths: &RipuhPaths) -> Result<()> {
    let path = paths.edge_dir.join("detached-routes");
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(&path, e)),
    }
}

pub(crate) fn validate_retained_routes(paths: &RipuhPaths, routes: &[super::EdgeRoute]) -> Result<()> {
    let apps = crate::app::AppRegistry::new(paths.clone());
    for route in routes { apps.load(&route.app)?; }
    Ok(())
}
