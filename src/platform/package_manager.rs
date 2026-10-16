//! Package-management seam for host bootstrap and optional modules.

use crate::error::Result;
use crate::util::command::{CommandRunner, CommandSpec};

pub trait PackageManager {
    fn update(&self) -> Result<()>;
    fn upgrade(&self) -> Result<()>;
    fn install(&self, packages: &[&str]) -> Result<()>;
}

pub struct AptPackageManager<'a, R: CommandRunner> {
    runner: &'a R,
}

impl<'a, R: CommandRunner> AptPackageManager<'a, R> {
    pub fn new(runner: &'a R) -> Self {
        Self { runner }
    }

    fn checked(&self, spec: CommandSpec) -> Result<()> {
        let spec = spec.env("DEBIAN_FRONTEND", "noninteractive");
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}

impl<R: CommandRunner> PackageManager for AptPackageManager<'_, R> {
    fn update(&self) -> Result<()> {
        self.checked(CommandSpec::new("apt-get").arg("update"))
    }

    fn upgrade(&self) -> Result<()> {
        self.checked(CommandSpec::new("apt-get").args(["upgrade", "-y"]))
    }

    fn install(&self, packages: &[&str]) -> Result<()> {
        let spec = packages.iter().fold(
            CommandSpec::new("apt-get").args(["install", "-y", "--"]),
            |spec, package| spec.arg(*package),
        );
        self.checked(spec)
    }
}
