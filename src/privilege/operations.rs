//! Root-side semantic operations invoked by `ripuh-priv`.
//!
//! Every operation re-loads or derives trusted host identity from fixed RIPUH paths. This
//! module never accepts an arbitrary shell command, systemd unit name, or write destination.

use crate::app::{AppName, AppRegistry, RawAppConfig, SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::deploy_keys::{DeployIdentityName, DeployKeyRegistry};
use crate::deployment::artifact::MAX_ARCHIVE_BYTES;
use crate::deployment::{ArtifactName, DeploymentEngine, HttpHealthChecker, ReleaseId};
use crate::edge::{EdgeHost, EdgeManager, EdgeRoute, RawEdgeRoute};
use crate::error::{io_error, Result, RipuhError};
use crate::hooks::{HookContext, HookDispatcher, HookId, HookRegistry};
use crate::platform::{ServiceManager, SystemdServiceManager, UbuntuUserManager, UserManager};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use uuid::Uuid;

pub fn ensure_running_as_root<R: CommandRunner>(runner: &R) -> Result<()> {
    let spec = CommandSpec::new("id").arg("-u");
    let output = runner.run(&spec)?.ensure_success(&spec)?;
    if output.stdout_string() != "0" {
        return Err(RipuhError::Privilege(
            "ripuh-priv must run as root (normally via sudo from ripuh)".to_owned(),
        ));
    }
    Ok(())
}

pub struct PrivilegedOperations<'a, R: CommandRunner> {
    runner: &'a R,
    paths: RipuhPaths,
    hook_depth: u32,
}

impl<'a, R: CommandRunner> PrivilegedOperations<'a, R> {
    pub fn production(runner: &'a R, hook_depth: u32) -> Self {
        Self {
            runner,
            paths: RipuhPaths::production(),
            hook_depth,
        }
    }

    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self {
            runner,
            paths,
            hook_depth: 0,
        }
    }

    pub fn with_hook_depth(runner: &'a R, paths: RipuhPaths, hook_depth: u32) -> Self {
        Self {
            runner,
            paths,
            hook_depth,
        }
    }

    pub(crate) fn paths(&self) -> &RipuhPaths {
        &self.paths
    }

    pub(crate) fn runner(&self) -> &R {
        self.runner
    }

    pub(crate) fn hook_depth(&self) -> u32 {
        self.hook_depth
    }

    pub fn install_app(&self, raw: RawAppConfig) -> Result<()> {
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.validate_raw(raw.clone())?;
        if registry.config_path(&config.name).exists() {
            return Err(RipuhError::AppAlreadyExists(config.name.to_string()));
        }

        let home = self.paths.linux_homes_root().join(config.name.as_str());
        UbuntuUserManager::new(self.runner).ensure_system_user(&config.service_user, &home)?;
        crate::deployment::activation::check_ordinary(&config.install_root)?;
        crate::deployment::activation::check_ordinary(&config.install_root.join("releases"))?;
        fs::create_dir_all(&config.install_root)
            .map_err(|err| io_error(&config.install_root, err))?;
        let releases = config.install_root.join("releases");
        fs::create_dir_all(&releases).map_err(|err| io_error(&releases, err))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&config.install_root, &releases] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755))
                    .map_err(|err| io_error(path, err))?;
            }
        }
        fs::create_dir_all(&self.paths.env_dir)
            .map_err(|err| io_error(&self.paths.env_dir, err))?;
        if !config.environment_file.exists() {
            write_atomic(&config.environment_file, b"", 0o640)?;
        }

        let units = SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone());
        units.install(&config)?;
        if let Err(error) = registry.register(raw) {
            let _ = units.remove(&config);
            return Err(error);
        }

        let services = SystemdServiceManager::new(self.runner);
        if let Err(error) = services.enable(&config) {
            let _ = registry.remove_registration(&config.name);
            let _ = units.remove(&config);
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_app(&self, name: &AppName) -> Result<()> {
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.load(name)?;
        let services = SystemdServiceManager::new(self.runner);
        services.stop(&config)?;
        services.disable(&config)?;
        SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone())
            .remove(&config)?;
        registry.remove_registration(name)
    }

    pub fn service_action(&self, name: &AppName, action: &str) -> Result<()> {
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.load(name)?;
        let services = SystemdServiceManager::new(self.runner);
        let result = match action {
            "start" => services.start(&config),
            "stop" => services.stop(&config),
            "restart" => services.restart(&config),
            "enable" => services.enable(&config),
            "disable" => services.disable(&config),
            _ => Err(RipuhError::Privilege(format!(
                "unsupported service action '{action}'"
            ))),
        };

        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        match result {
            Ok(()) => {
                let event = match action {
                    "start" => Some("service.started"),
                    "stop" => Some("service.stopped"),
                    "restart" => Some("service.restarted"),
                    _ => None,
                };
                if let Some(event) = event {
                    let _ = hooks.dispatch(
                        event,
                        &HookContext {
                            app: Some(name.clone()),
                            ..Default::default()
                        },
                        false,
                    );
                }
                Ok(())
            }
            Err(error) => {
                let _ = hooks.dispatch(
                    "service.failed",
                    &HookContext {
                        app: Some(name.clone()),
                        message: Some(error.to_string()),
                        ..Default::default()
                    },
                    false,
                );
                Err(error)
            }
        }
    }

    /// Copy an operator-provided artifact stream into root-controlled staging before
    /// validation. The bounded copy prevents stdin from bypassing archive size limits.
    pub fn deploy_from_reader(
        &self,
        name: &AppName,
        artifact: &ArtifactName,
        checksum: &str,
        reader: &mut dyn Read,
    ) -> Result<()> {
        if &artifact.app != name {
            return Err(RipuhError::Validation(format!(
                "artifact belongs to '{}' not '{name}'",
                artifact.app
            )));
        }

        fs::create_dir_all(&self.paths.staging_dir)
            .map_err(|err| io_error(&self.paths.staging_dir, err))?;
        let temp = self
            .paths
            .staging_dir
            .join(format!(".manual-upload-{}.tar.gz", Uuid::new_v4()));

        let result = (|| -> Result<()> {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|err| io_error(&temp, err))?;
            let mut limited = reader.take(MAX_ARCHIVE_BYTES + 1);
            let copied = std::io::copy(&mut limited, &mut output)
                .map_err(|err| io_error(&temp, err))?;
            output.flush().map_err(|err| io_error(&temp, err))?;
            if copied > MAX_ARCHIVE_BYTES {
                return Err(RipuhError::Validation(format!(
                    "artifact exceeds {} byte limit",
                    MAX_ARCHIVE_BYTES
                )));
            }
            self.deploy_file(name, artifact, checksum, &temp)
        })();

        let _ = fs::remove_file(&temp);
        result
    }

    pub fn deploy_file(
        &self,
        name: &AppName,
        artifact: &ArtifactName,
        checksum: &str,
        path: &Path,
    ) -> Result<()> {
        let services = SystemdServiceManager::new(self.runner);
        let health = HttpHealthChecker;
        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        DeploymentEngine::new(self.paths.clone(), &services, &health, &hooks)
            .deploy(name, artifact, path, checksum)?;
        Ok(())
    }

    pub fn rollback(
        &self,
        name: &AppName,
        release: Option<&ReleaseId>,
    ) -> Result<ReleaseId> {
        let services = SystemdServiceManager::new(self.runner);
        let health = HttpHealthChecker;
        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        DeploymentEngine::new(self.paths.clone(), &services, &health, &hooks)
            .rollback(name, release)
    }

    pub fn prune(&self, name: &AppName) -> Result<Vec<ReleaseId>> {
        let services = SystemdServiceManager::new(self.runner);
        let health = HttpHealthChecker;
        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        DeploymentEngine::new(self.paths.clone(), &services, &health, &hooks).prune(name)
    }

    pub fn updater_status(&self) -> Result<crate::updater::UpdaterStatus> {
        crate::updater::status(&self.paths)
    }

    pub fn deploy_key_add(&self, identity: &DeployIdentityName, key: &[u8]) -> Result<()> {
        DeployKeyRegistry::new(self.paths.clone()).add_bytes(identity, key)
    }

    pub fn deploy_key_remove(&self, identity: &DeployIdentityName) -> Result<()> {
        DeployKeyRegistry::new(self.paths.clone()).remove(identity)
    }

    pub fn hook_add(
        &self,
        event: String,
        app: Option<AppName>,
        order: i32,
        timeout_seconds: u32,
        script: &[u8],
    ) -> Result<HookId> {
        Ok(HookRegistry::new(self.paths.clone())
            .install(event, app, order, timeout_seconds, script)?
            .id)
    }

    pub fn hook_remove(&self, id: &HookId) -> Result<()> {
        HookRegistry::new(self.paths.clone()).remove(id)
    }

    pub fn hook_set_enabled(&self, id: &HookId, enabled: bool) -> Result<()> {
        HookRegistry::new(self.paths.clone()).set_enabled(id, enabled)?;
        Ok(())
    }

    pub fn hook_test(&self, id: &HookId) -> Result<()> {
        HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth).test(id)
    }

    pub fn edge_put(&self, raw: RawEdgeRoute, replace: bool) -> Result<EdgeRoute> {
        EdgeManager::new(self.runner, self.paths.clone()).put(raw, replace)
    }

    pub fn edge_remove(&self, host: &EdgeHost) -> Result<()> {
        EdgeManager::new(self.runner, self.paths.clone()).remove(host)
    }

    pub fn edge_test(&self) -> Result<()> {
        EdgeManager::new(self.runner, self.paths.clone()).test()
    }

    pub fn edge_reload(&self) -> Result<()> {
        EdgeManager::new(self.runner, self.paths.clone()).reload()
    }

    pub fn edge_tls_issue(&self, host: &EdgeHost) -> Result<()> {
        EdgeManager::new(self.runner, self.paths.clone()).issue(host)
    }

    pub fn edge_tls_renew(&self, dry_run: bool) -> Result<()> {
        EdgeManager::new(self.runner, self.paths.clone()).renew(dry_run)
    }
}
