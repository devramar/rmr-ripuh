//! Application lifecycle facade. Registry configuration is authoritative; native service
//! observation is separate from release selection and deployment history.

use crate::app::{AppConfig, AppName, AppRegistry};
use crate::error::Result;
use crate::platform::{LogOptions, ServiceManager, ServiceStatus};

#[derive(Clone, Debug)]
pub struct AppStatus {
    pub config: AppConfig,
    pub service: ServiceStatus,
}

/// Uses the supplied service adapter, which determines how lifecycle privilege
/// is enforced. The facade itself does not elevate or run arbitrary commands.
pub struct AppManager<S: ServiceManager> {
    registry: AppRegistry,
    services: S,
}

impl<S: ServiceManager> AppManager<S> {
    pub fn new(registry: AppRegistry, services: S) -> Self {
        Self { registry, services }
    }

    pub fn registry(&self) -> &AppRegistry {
        &self.registry
    }

    pub fn list(&self) -> Result<Vec<AppStatus>> {
        self.registry
            .list()?
            .into_iter()
            .map(|config| {
                let service = self.services.status(&config)?;
                Ok(AppStatus { config, service })
            })
            .collect()
    }

    pub fn status(&self, name: &AppName) -> Result<AppStatus> {
        let config = self.registry.load(name)?;
        let service = self.services.status(&config)?;
        Ok(AppStatus { config, service })
    }

    pub fn start(&self, name: &AppName) -> Result<()> {
        let app = self.registry.load(name)?;
        self.services.start(&app)
    }

    pub fn stop(&self, name: &AppName) -> Result<()> {
        let app = self.registry.load(name)?;
        self.services.stop(&app)
    }

    pub fn restart(&self, name: &AppName) -> Result<()> {
        let app = self.registry.load(name)?;
        self.services.restart(&app)
    }

    pub fn logs(&self, name: &AppName, options: &LogOptions) -> Result<()> {
        let app = self.registry.load(name)?;
        self.services.logs(&app, options)
    }
}
