//! Host user-management seam.

use crate::app::ServiceUser;
use crate::error::{Result, RipuhError};
use crate::util::command::{CommandRunner, CommandSpec};

pub trait UserManager {
    fn exists(&self, user: &ServiceUser) -> Result<bool>;
    fn ensure_system_user(&self, user: &ServiceUser) -> Result<()>;
}

pub struct UbuntuUserManager<'a, R: CommandRunner> {
    runner: &'a R,
}

impl<'a, R: CommandRunner> UbuntuUserManager<'a, R> {
    pub fn new(runner: &'a R) -> Self {
        Self { runner }
    }

    pub fn named_user_exists(&self, user: &str) -> Result<bool> {
        validate_host_username(user)?;
        let spec = CommandSpec::new("id").args(["-u", user]);
        Ok(self.runner.run(&spec)?.is_success())
    }

    pub fn ensure_named_system_user(&self, user: &str, shell: &str) -> Result<()> {
        validate_host_username(user)?;
        if self.named_user_exists(user)? {
            return Ok(());
        }

        let spec = CommandSpec::new("useradd").args([
            "--system",
            "--no-create-home",
            "--user-group",
            "--shell",
            shell,
            "--",
            user,
        ]);
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}

impl<R: CommandRunner> UserManager for UbuntuUserManager<'_, R> {
    fn exists(&self, user: &ServiceUser) -> Result<bool> {
        self.named_user_exists(user.as_str())
    }

    fn ensure_system_user(&self, user: &ServiceUser) -> Result<()> {
        self.ensure_named_system_user(user.as_str(), "/usr/sbin/nologin")
    }
}

pub fn validate_host_username(user: &str) -> Result<()> {
    let bytes = user.as_bytes();
    let valid = (1..=32).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0] == b'_')
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'_' | b'-')
        });

    if valid {
        Ok(())
    } else {
        Err(RipuhError::Validation(format!(
            "invalid host user name '{user}'"
        )))
    }
}
