//! Package-management seam for host bootstrap and optional modules.

use crate::error::{Result, RipuhError};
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

    /// On a no-upgrade install, leave installed dependencies alone (including SSH).
    /// Query errors other than a missing package fail closed instead of invoking apt.
    pub fn ensure_installed(&self, packages: &[&str]) -> Result<()> {
        let mut missing = Vec::new();
        for package in packages {
            let spec = CommandSpec::new("dpkg-query")
                .args(["-W", "-f=${db:Status-Status}", "--", *package]);
            let output = self.runner.run(&spec)?;
            match (output.code, output.stdout_string().as_str()) {
                (Some(0), "installed") => {},
                (Some(0), "not-installed" | "config-files") | (Some(1), "") => missing.push(*package),
                (Some(0), _) => return Err(RipuhError::Validation(format!(
                    "package '{package}' is not fully configured; repair dpkg before installing RIPUH"
                ))),
                _ => return output.ensure_success(&spec).map(|_| ())
            }
        }
        if missing.is_empty() { return Ok(()); }
        self.update()?;
        self.checked(CommandSpec::new("apt-get").args(["install", "-y", "--no-upgrade", "--"]).args(missing))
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
