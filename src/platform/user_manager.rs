use crate::app::ServiceUser;
use crate::error::Result;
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
}

impl<R: CommandRunner> UserManager for UbuntuUserManager<'_, R> {
    fn exists(&self, user: &ServiceUser) -> Result<bool> {
        let spec = CommandSpec::new("id").args(["-u", user.as_str()]);
        Ok(self.runner.run(&spec)?.is_success())
    }

    fn ensure_system_user(&self, user: &ServiceUser) -> Result<()> {
        if self.exists(user)? {
            return Ok(());
        }
        let spec = CommandSpec::new("useradd").args([
            "--system",
            "--no-create-home",
            "--user-group",
            "--shell",
            "/usr/sbin/nologin",
            "--",
            user.as_str(),
        ]);
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}
