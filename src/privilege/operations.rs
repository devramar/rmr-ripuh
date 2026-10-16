use crate::app::{AppName, AppRegistry, RawAppConfig, SystemdUnitStore};
use crate::config::RipuhPaths;
use crate::error::{io_error, Result, RipuhError};
use crate::platform::{ServiceManager, SystemdServiceManager, UbuntuUserManager, UserManager};
use crate::util::atomic_file::write_atomic;
use crate::util::command::{CommandRunner, CommandSpec};
use std::fs;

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
}

impl<'a, R: CommandRunner> PrivilegedOperations<'a, R> {
    pub fn production(runner: &'a R) -> Self {
        Self { runner, paths: RipuhPaths::production() }
    }

    pub fn new(runner: &'a R, paths: RipuhPaths) -> Self {
        Self { runner, paths }
    }

    pub fn install_app(&self, raw: RawAppConfig) -> Result<()> {
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.validate_raw(raw.clone())?;
        if registry.config_path(&config.name).exists() {
            return Err(RipuhError::AppAlreadyExists(config.name.to_string()));
        }

        UbuntuUserManager::new(self.runner).ensure_system_user(&config.service_user)?;
        fs::create_dir_all(&config.install_root).map_err(|e| io_error(&config.install_root, e))?;
        fs::create_dir_all(&self.paths.env_dir).map_err(|e| io_error(&self.paths.env_dir, e))?;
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
        // Stop may fail if it was never running; disabling/removal should still proceed only
        // when systemd itself is reachable. A not-running service normally returns success.
        services.stop(&config)?;
        services.disable(&config)?;
        SystemdUnitStore::new(self.runner, self.paths.systemd_unit_dir.clone()).remove(&config)?;
        registry.remove_registration(name)?;
        Ok(())
    }

    pub fn service_action(&self, name: &AppName, action: &str) -> Result<()> {
        let registry = AppRegistry::new(self.paths.clone());
        let config = registry.load(name)?;
        let services = SystemdServiceManager::new(self.runner);
        match action {
            "start" => services.start(&config),
            "stop" => services.stop(&config),
            "restart" => services.restart(&config),
            "enable" => services.enable(&config),
            "disable" => services.disable(&config),
            _ => Err(RipuhError::Privilege(format!("unsupported service action '{action}'"))),
        }
    }
}
