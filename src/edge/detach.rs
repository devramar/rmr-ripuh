//! Explicit provider unplug. Desired routes survive; native ownership is checked before removal.

use super::{EdgeProviderKind, CERTBOT_SERVICE, CERTBOT_TIMER, certbot_service, certbot_timer, renewal_hook, load_provider_selection};
use super::manager::edge_lock;
use super::selection::{finish_detach, persist_selection};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::util::{atomic_file::write_atomic, command::{CommandRunner, CommandSpec}};
use std::{fs, path::Path};

fn owned_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
                    return Err(RipuhError::Validation(format!("untrusted edge file: {}", path.display())));
                }
            }
            Ok(Some(fs::read(path).map_err(|e| io_error(path, e))?))
        }
        Ok(_) => Err(RipuhError::Validation(format!("not a regular edge file: {}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(path, e)),
    }
}

pub(crate) fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(path, e)),
    }
}

pub(crate) fn check_nginx_config(paths: &RipuhPaths) -> Result<Option<Vec<u8>>> {
    let config = owned_bytes(&paths.nginx_config_file)?;
    if config.as_ref().is_some_and(|bytes| !bytes.starts_with(b"# Managed by RIPUH. Manual edits will be replaced.\n")) {
        return Err(RipuhError::Validation("refusing to overwrite or remove foreign Nginx configuration".into()));
    }
    Ok(config)
}

fn checked<R: CommandRunner>(runner: &R, spec: CommandSpec) -> Result<()> {
    runner.run(&spec)?.ensure_success(&spec)?;
    Ok(())
}

fn unplug_nginx<R: CommandRunner>(runner: &R, paths: &RipuhPaths) -> Result<()> {
    let previous = check_nginx_config(paths)?;
    let service = paths.systemd_unit_dir.join(CERTBOT_SERVICE);
    let timer = paths.systemd_unit_dir.join(CERTBOT_TIMER);
    let hook = &paths.certbot_deploy_hook;
    let service_bytes = owned_bytes(&service)?;
    let timer_bytes = owned_bytes(&timer)?;
    let hook_bytes = owned_bytes(hook)?;
    for (bytes, expected) in [(&service_bytes, certbot_service()), (&timer_bytes, certbot_timer()), (&hook_bytes, renewal_hook())] {
        if bytes.as_ref().is_some_and(|bytes| bytes.as_slice() != expected.as_bytes()) {
            return Err(RipuhError::Validation("refusing to remove foreign Certbot integration".into()));
        }
    }
    // Stop the owned renewal timer and any running renewal before removing its hook.
    if timer_bytes.is_some() {
        checked(runner, CommandSpec::new("systemctl").args(["disable", "--now", CERTBOT_TIMER]))?;
    }
    if service_bytes.is_some() {
        checked(runner, CommandSpec::new("systemctl").args(["stop", CERTBOT_SERVICE]))?;
    }
    // Validate/reload even when an interrupted previous detach already unlinked the
    // file. Nginx can still be serving its old in-memory generation.
    remove_file(&paths.nginx_config_file)?;
    let activation = (|| -> Result<()> {
        checked(runner, CommandSpec::new("nginx").arg("-t"))?;
        let status = CommandSpec::new("systemctl").args(["is-active", "--quiet", "nginx"]);
        let output = runner.run(&status)?;
        match output.code {
            Some(0) => checked(runner, CommandSpec::new("systemctl").args(["reload", "nginx"])),
            Some(3 | 4) => Ok(()),
            _ => Err(RipuhError::Message("could not determine Nginx service state".into())),
        }
    })();
    if let Err(error) = activation {
        if let Some(previous) = previous {
            write_atomic(&paths.nginx_config_file, &previous, 0o644)?;
            let _ = checked(runner, CommandSpec::new("systemctl").args(["reload", "nginx"]));
        }
        if timer_bytes.is_some() {
            let _ = checked(runner, CommandSpec::new("systemctl").args(["enable", "--now", CERTBOT_TIMER]));
        }
        return Err(error);
    }
    remove_file(&service)?;
    remove_file(&timer)?;
    remove_file(hook)?;
    checked(runner, CommandSpec::new("systemctl").arg("daemon-reload"))?;
    if timer_bytes.is_some() || super::module_is_installed(paths, "auto-tls") {
        // The system package and certificates are retained; restore its native scheduler.
        let _ = checked(runner, CommandSpec::new("systemctl").args(["enable", "--now", "certbot.timer"]));
    }
    remove_file(&paths.module_marker("auto-tls"))?;
    remove_file(&paths.module_marker("nginx"))
}

/// Unplug the active provider (or a matching named provider). Does not remove apt
/// packages, public DNS, application data, or the desired route registry.
pub fn uninstall_provider<R: CommandRunner>(runner: &R, paths: &RipuhPaths, expected: Option<EdgeProviderKind>) -> Result<()> {
    let _lock = edge_lock(paths)?;
    let selected = load_provider_selection(paths)?;
    selected.require_supported(paths.platform)?;
    if expected.is_some_and(|kind| kind != selected) {
        return Err(RipuhError::Validation(format!("cannot uninstall requested provider; selected provider is '{selected}'")));
    }
    if selected == EdgeProviderKind::None { return Ok(()); }
    // Persist inferred legacy ownership before removing its marker, so interrupted
    // teardown can be retried without accidentally selecting another provider.
    persist_selection(paths, selected)?;
    match selected {
        EdgeProviderKind::Nginx => unplug_nginx(runner, paths)?,
        EdgeProviderKind::Cloudflare => {
            super::cloudflare::unplug_cloudflare(runner, paths)?;
            remove_file(&paths.module_marker("cloudflare"))?;
        }
        _ => return Err(RipuhError::Validation("unsupported edge provider uninstall".into())),
    }
    finish_detach(paths)
}
