//! Root-side semantic operations invoked by `ripuh-priv`.
//!
//! Every operation re-loads or derives trusted host identity from fixed RIPUH paths. This
//! module never accepts an arbitrary shell command, systemd unit name, or write destination.

use crate::app::{AppName, AppRegistry, RawAppConfig, SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::deploy_keys::{DeployIdentityName, DeployKeyRegistry};
use crate::deployment::artifact::MAX_ARCHIVE_BYTES;
use crate::deployment::{ArtifactName, DeploymentEngine, AssumeHealthy, ReleaseId};
use crate::edge::{EdgeHost, EdgeManager, EdgeRoute, RawEdgeRoute};
use crate::error::{Result, RipuhError, io_error};
use crate::hooks::{HookContext, HookDispatcher, HookId, HookRegistry};
use crate::platform::{ServiceManager, SystemdServiceManager, UbuntuUserManager};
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
        self.install_app_with_environment(raw, None)
    }

    pub fn install_app_with_environment(&self, raw: RawAppConfig, environment: Option<&str>) -> Result<()> {
        if let Some(text) = environment { crate::app::validate_environment_input(text)?; }
        let registry = AppRegistry::new(self.paths.clone());
        let _registry_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join("linux-apps.lock"))?;
        let config = registry.validate_new(raw.clone())?;
        let _app_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{}.lock", config.name)))?;
        let home = self.paths.linux_homes_root().join(config.name.as_str());
        let releases = config.install_root.join("releases");
        let units = SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone());
        let unit_path = units.path_for(&config.name);
        for path in [&home, &config.install_root, &releases, &config.environment_file, &unit_path, &registry.config_path(&config.name)] {
            crate::deployment::activation::check_ordinary(path)?;
        }
        if unit_path.exists() && !units.matches(&config)? {
            return Err(RipuhError::Validation("existing systemd unit does not match the requested service".into()));
        }
        if environment.is_some() && config.environment_file.exists() {
            return Err(RipuhError::Validation("environment file already exists; refusing to overwrite retained data".into()));
        }
        if config.environment_file.exists() {
            let text = fs::read_to_string(&config.environment_file).map_err(|e| io_error(&config.environment_file, e))?;
            crate::app::validate_environment_input(&text)?;
        }
        let unit_existed = unit_path.exists();
        let home_existed = home.exists();
        let mut account_created = false;
        let mut dirs_created = Vec::new();
        let mut env_created = false;
        let mut registered = false;
        let mut enable_attempted = false;
        let services = SystemdServiceManager::new(self.runner);
        let result = (|| -> Result<()> {
            UbuntuUserManager::new(self.runner).ensure_recorded(&config.service_user, &home, &mut account_created)?;
            create_tracked_dirs(&releases, &mut dirs_created, 0o755)?;
            create_tracked_dirs(&self.paths.env_dir, &mut dirs_created, 0o750)?;
            if !config.environment_file.exists() {
                if let Some(parent) = config.environment_file.parent() {
                    create_tracked_dirs(parent, &mut dirs_created, 0o750)?;
                }
                write_atomic(&config.environment_file, environment.unwrap_or_default().as_bytes(), 0o640)?;
                env_created = true;
            }
            units.install(&config)?;
            registry.register(raw)?;
            registered = true;
            enable_attempted = true;
            services.enable(&config)?;
            Ok(())
        })();
        if let Err(error) = result {
            let mut failures = Vec::new();
            if enable_attempted && !unit_existed {
                if let Err(e) = services.disable(&config) { failures.push(format!("disable service: {e}")); }
            }
            if registered {
                if let Err(e) = registry.remove_registration(&config.name) { failures.push(format!("remove registration: {e}")); }
            }
            if !unit_existed && unit_path.exists() {
                if let Err(e) = units.remove(&config) { failures.push(format!("remove unit: {e}")); }
            }
            if env_created {
                // Only remove the environment file if it still contains the exact bytes we created.
                match fs::read(&config.environment_file) {
                    Ok(bytes) if bytes.as_slice() == environment.unwrap_or_default().as_bytes() => {
                        if let Err(e) = fs::remove_file(&config.environment_file) { failures.push(format!("remove environment file: {e}")); }
                    }
                    Ok(_) => failures.push("new environment file changed; retained".into()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
                    Err(e) => failures.push(format!("inspect environment file: {e}")),
                }
            }
            for dir in dirs_created.iter().rev() {
                if let Err(e) = fs::remove_dir(dir) { failures.push(format!("remove empty directory {}: {e}", dir.display())); }
            }
            if !home_existed && home.exists() {
                if let Err(e) = fs::remove_dir(&home) { failures.push(format!("remove empty home: {e}")); }
            }
            if account_created && !home.exists() && !unit_path.exists() && !registry.config_path(&config.name).exists() {
                let spec = CommandSpec::new("userdel").args(["--", config.service_user.as_str()]);
                if let Err(e) = self.runner.run(&spec).and_then(|out| out.ensure_success(&spec)) { failures.push(format!("remove new service account: {e}")); }
            } else if account_created {
                failures.push("new service account retained because associated resources remain".into());
            }
            return if failures.is_empty() { Err(error) } else {
                Err(RipuhError::Message(format!("registration failed: {error}; cleanup incomplete: {}", failures.join("; "))))
            };
        }
        Ok(())
    }

    pub fn configure_app(&self, raw: RawAppConfig) -> Result<()> {
        let _registry_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join("linux-apps.lock"))?;
        let name = AppName::parse(raw.name.clone())?;
        let _app_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{name}.lock")))?;
        let registry = AppRegistry::new(self.paths.clone());
        let previous = registry.load(&name)?;
        let config = registry.validate_edit(raw)?;
        // Existing releases and private data are never moved or rewritten by an edit.
        if previous.entrypoint != config.entrypoint && crate::deployment::ReleaseStore::current_release(&config)?.is_some() {
            crate::app::runtime::resolve(&config)?;
        }
        let units = SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone());
        let text = toml::to_string_pretty(&config.to_raw())?;
        units.replace(&previous, &config)?;
        if let Err(error) = write_atomic(&registry.config_path(&name), text.as_bytes(), 0o644) {
            return match units.replace(&config, &previous) {
                Ok(()) => Err(error),
                Err(cleanup) => Err(RipuhError::Message(format!("configuration update failed: {error}; unit restoration failed: {cleanup}"))),
            };
        }
        Ok(())
    }

    /// Return a private snapshot of the registered application's environment.
    pub fn read_environment(&self, name: &AppName) -> Result<crate::app::EnvironmentSnapshot> {
        let _lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{name}.lock")))?;
        self.environment_snapshot(name).map(|(_, snapshot)| snapshot)
    }

    /// Compare and replace under the application lock. A stale editor must never
    /// silently overwrite a newer edit. The destination is derived from the registry.
    pub fn replace_environment(&self, name: &AppName, request: &crate::app::EnvironmentReplacement) -> Result<()> {
        crate::app::validate_environment_input(&request.text)?;
        let _lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{name}.lock")))?;
        let (path, current) = self.environment_snapshot(name)?;
        if current.revision != request.revision {
            return Err(RipuhError::Validation("environment changed since editing began; reopen the editor before retrying".into()));
        }
        if current.text != request.text {
            write_atomic(&path, request.text.as_bytes(), 0o600)?;
        }
        Ok(())
    }

    #[cfg(unix)]
    fn environment_snapshot(&self, name: &AppName) -> Result<(std::path::PathBuf, crate::app::EnvironmentSnapshot)> {
        use sha2::{Digest, Sha256};
        use std::os::unix::fs::MetadataExt;
        if self.paths.platform != crate::platform::HostPlatform::Linux {
            return Err(RipuhError::UnsupportedPlatform("Windows environment editing awaits W6 parity".into()));
        }
        let config = AppRegistry::new(self.paths.clone()).load(name)?;
        let path = config.environment_file;
        crate::deployment::activation::check_ordinary(&path)?;
        let owner = unsafe { libc::geteuid() };
        // Require trusted parents. Production also verifies /etc and /; isolated
        // tests start at their injected configuration root, not the shared /tmp.
        let production = self.paths.config_root == Path::new("/etc/ripuh");
        for parent in path.ancestors().skip(1) {
            let meta = fs::symlink_metadata(parent).map_err(|e| io_error(parent, e))?;
            if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o022 != 0 {
                return Err(RipuhError::Validation("unsafe environment directory ownership or permissions".into()));
            }
            if !production && parent == self.paths.config_root.as_path() { break; }
        }
        let meta = fs::symlink_metadata(&path).map_err(|e| io_error(&path, e))?;
        if !meta.is_file() || meta.uid() != owner || meta.gid() != unsafe { libc::getegid() }
            || !matches!(meta.mode() & 0o7777, 0o600 | 0o640) || meta.nlink() != 1 {
            return Err(RipuhError::Validation("environment must be an administrator-owned regular file (mode 0600 or 0640, no hard links)".into()));
        }
        let text = crate::util::secure_file::read_text_nofollow_limited(&path, 1024 * 1024)?;
        let mut digest = Sha256::new();
        digest.update(path.to_string_lossy().as_bytes());
        digest.update([0]);
        digest.update(text.as_bytes());
        let revision = format!("{:x}", digest.finalize());
        Ok((path, crate::app::EnvironmentSnapshot { revision, text }))
    }

    #[cfg(not(unix))]
    fn environment_snapshot(&self, _name: &AppName) -> Result<(std::path::PathBuf, crate::app::EnvironmentSnapshot)> {
        Err(RipuhError::UnsupportedPlatform("Windows environment editing awaits W6 parity".into()))
    }

    pub fn remove_app(&self, name: &AppName) -> Result<()> {
        let _edge_lock = crate::edge::edge_lock(&self.paths)?;
        let references: Vec<_> = crate::edge::EdgeRouteRegistry::new(self.paths.clone()).list()?.into_iter()
            .filter(|route| &route.app == name).map(|route| route.host.to_string()).collect();
        if !references.is_empty() {
            return Err(RipuhError::Validation(format!("remove edge routes referencing '{name}' first: {}", references.join(", "))));
        }
        let _registry_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join("linux-apps.lock"))?;
        let _app_lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{name}.lock")))?;
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.load(name)?;
        let services = SystemdServiceManager::new(self.runner);
        services.stop(&config)?;
        services.disable(&config)?;
        SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone()).remove(&config)?;
        registry.remove_registration(name)
    }

    pub fn service_action(&self, name: &AppName, action: &str) -> Result<()> {
        let lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{name}.lock")))?;
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.load(name)?;
        let services = SystemdServiceManager::new(self.runner);
        let recovery = if matches!(action, "stop" | "restart") {
            let selected = crate::deployment::ReleaseStore::current_release(&config)?;
            let recovery = crate::deployment::selection::SelectionPins::recovery_target(&config, &services, selected.as_ref())?;
            recovery.filter(|id| Some(id) != selected.as_ref())
        } else { None };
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

        if result.is_ok() && matches!(action, "stop" | "restart") {
            if let Some(recovery) = recovery {
                let store = crate::deployment::AppStateStore::new(self.paths.clone());
                let mut state = store.load(name)?;
                state.previous_release = Some(recovery.to_string());
                store.save(name, &state)?;
            }
            crate::deployment::selection::SelectionPins::clear(&config)?;
        }
        drop(lock);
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
            let copied =
                std::io::copy(&mut limited, &mut output).map_err(|err| io_error(&temp, err))?;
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
        let health = AssumeHealthy;
        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        DeploymentEngine::new(self.paths.clone(), &services, &health, &hooks)
            .deploy(name, artifact, path, checksum)?;
        Ok(())
    }

    pub fn rollback(&self, name: &AppName, release: Option<&ReleaseId>) -> Result<ReleaseId> {
        let services = SystemdServiceManager::new(self.runner);
        let health = AssumeHealthy;
        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        DeploymentEngine::new(self.paths.clone(), &services, &health, &hooks)
            .rollback(name, release)
    }

    pub fn set_version(&self, name: &AppName, release: &ReleaseId, restart_now: bool) -> Result<()> {
        let services = SystemdServiceManager::new(self.runner);
        let health = AssumeHealthy;
        let hooks = HookDispatcher::new(self.runner, self.paths.clone(), self.hook_depth);
        DeploymentEngine::new(self.paths.clone(), &services, &health, &hooks).set_version(name, release, restart_now)
    }

    pub fn report_versions(&self, name: &AppName, list: bool) -> Result<()> {
        let _lock = crate::util::lock::FileLock::acquire(self.paths.locks_dir.join(format!("app-{name}.lock")))?;
        let app = AppRegistry::new(self.paths.clone()).load(name)?;
        let state = crate::deployment::AppStateStore::new(self.paths.clone()).load(name)?;
        crate::deployment::selection::print_versions(&app, &SystemdServiceManager::new(self.runner), state.previous_release.as_deref(), list)
    }

    pub fn prune(&self, name: &AppName) -> Result<Vec<ReleaseId>> {
        let services = SystemdServiceManager::new(self.runner);
        let health = AssumeHealthy;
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

fn create_tracked_dirs(path: &Path, created: &mut Vec<std::path::PathBuf>, mode: u32) -> Result<()> {
    crate::deployment::activation::check_ordinary(path)?;
    if path.is_dir() { return Ok(()); }
    if let Some(parent) = path.parent() { create_tracked_dirs(parent, created, mode)?; }
    fs::create_dir(path).map_err(|e| io_error(path, e))?;
    created.push(path.to_path_buf());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| io_error(path, e))?;
    }
    Ok(())
}
