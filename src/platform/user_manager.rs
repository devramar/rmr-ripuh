//! Host user-management seam.

use crate::app::ServiceUser;
use crate::error::{Result, RipuhError};
use crate::util::command::{CommandRunner, CommandSpec};
use std::path::Path;

pub trait UserManager {
    fn exists(&self, user: &ServiceUser) -> Result<bool>;
    fn ensure_system_user(&self, user: &ServiceUser, home: &Path) -> Result<()>;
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

    fn ensure_system_user(&self, user: &ServiceUser, home: &Path) -> Result<()> {
        let mut created = false;
        self.ensure_recorded(user, home, &mut created)
    }
}

impl<R: CommandRunner> UbuntuUserManager<'_, R> {
    pub(crate) fn ensure_recorded(
        &self,
        user: &ServiceUser,
        home: &Path,
        created: &mut bool,
    ) -> Result<()> {
        crate::deployment::activation::check_ordinary(home)?;
        let name = user.as_str();
        let shell = "/usr/sbin/nologin";
        if self.exists(user)? {
            // An existing account must already have the exact app home and nologin shell.
            // Do not silently adopt or repurpose unrelated accounts.
            let spec = CommandSpec::new("getent").args(["passwd", name]);
            let output = self
                .runner
                .run(&spec)?
                .ensure_success(&spec)?
                .stdout_string();
            let fields: Vec<_> = output.split(':').collect();
            if fields.len() != 7
                || fields[0] != name
                || !fields[2].parse::<u32>().is_ok_and(|uid| uid != 0)
                || Path::new(fields[5]) != home
                || fields[6] != shell
            {
                return Err(RipuhError::Validation(format!(
                    "existing account '{name}' does not match its RIPUH home and shell"
                )));
            }
        } else {
            if home.exists() {
                return Err(RipuhError::Validation(
                    "refusing to adopt a pre-existing home for a newly created service identity"
                        .into(),
                ));
            }
            let spec = CommandSpec::new("useradd")
                .args([
                    "--system",
                    "--no-create-home",
                    "--user-group",
                    "--shell",
                    shell,
                    "--home-dir",
                ])
                .arg(home.as_os_str())
                .args(["--", name]);
            self.runner.run(&spec)?.ensure_success(&spec)?;
            *created = true;
        }
        // Parent is root-owned. Never traverse application-owned descendants as root.
        match std::fs::symlink_metadata(home) {
            Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => {
                return Err(RipuhError::Validation(format!(
                    "invalid application home: {}",
                    home.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let spec = CommandSpec::new("install")
            .args(["-d", "-o", name, "-g", name, "-m", "0700"])
            .arg(home.as_os_str());
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}

pub fn validate_host_username(user: &str) -> Result<()> {
    let bytes = user.as_bytes();
    let valid = (1..=32).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0] == b'_')
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        });

    if valid {
        Ok(())
    } else {
        Err(RipuhError::Validation(format!(
            "invalid host user name '{user}'"
        )))
    }
}
