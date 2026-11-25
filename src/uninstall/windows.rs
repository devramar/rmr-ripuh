//! Windows W1 uninstall foundation.
//!
//! The packaged `UNINSTALL.ps1` removes the executable after this process exits because Windows
//! does not allow a running image to unlink itself. Full SCM/app preservation parity arrives W9.

use super::UninstallOptions;
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;

const ADMIN_CHECK: &str = concat!(
    "$identity=[Security.Principal.WindowsIdentity]::GetCurrent(); ",
    "$principal=[Security.Principal.WindowsPrincipal]::new($identity); ",
    "if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) ",
    "{ exit 0 } else { exit 1 }",
);

pub(super) fn uninstall<R: CommandRunner>(
    runner: &R,
    paths: &RipuhPaths,
    options: UninstallOptions,
) -> Result<()> {
    ensure_administrator(runner)?;

    let registry = crate::app::AppRegistry::new(paths.clone());
    let apps = registry.list()?;
    if !apps.is_empty() && !options.purge {
        return Err(RipuhError::Message("Windows replacement uninstall with registered services is not supported until W9; stop services and reinstall in place, or explicitly purge".into()));
    }
    #[cfg(windows)]
    if *paths == RipuhPaths::production() {
        crate::platform::windows::broker::stop_for_maintenance(paths)?;
        // Do not remove the broker if a concurrent registration appeared during shutdown.
        if !options.purge && !registry.list()?.is_empty() {
            return Err(RipuhError::Message(
                "applications remain registered; restart Ripuh.Host or explicitly purge".into(),
            ));
        }
        crate::platform::windows::broker::uninstall(paths)?;
    }
    if options.purge {
        #[cfg(windows)]
        for app in registry.list()? {
            crate::platform::windows::administration::remove(runner, paths, &app.name)?;
        }
        #[cfg(not(windows))]
        if !apps.is_empty() {
            return Err(RipuhError::UnsupportedPlatform(
                "SCM removal requires Windows".into(),
            ));
        }
        for path in [
            &paths.config_root,
            &paths.apps_root,
            &paths.state_root,
            &paths.ingress_root,
            &paths.logs_root,
        ] {
            if path.exists() {
                fs::remove_dir_all(path).map_err(|error| io_error(path, error))?;
            }
        }
    }

    println!(
        "Windows RIPUH control state prepared for removal{}; \
         packaged UNINSTALL.ps1 removes the running binary after exit",
        if options.purge {
            " and managed data purged"
        } else {
            ""
        }
    );
    Ok(())
}

fn ensure_administrator<R: CommandRunner>(runner: &R) -> Result<()> {
    let spec = CommandSpec::new("powershell.exe").args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        ADMIN_CHECK,
    ]);
    if runner.run(&spec)?.is_success() {
        Ok(())
    } else {
        Err(RipuhError::Privilege(
            "Windows uninstall requires an elevated Administrator shell".to_owned(),
        ))
    }
}
