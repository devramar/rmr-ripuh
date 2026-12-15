//! Workstation-side orchestration for host trust, bootstrap, and artifact upload.
//!
//! Profiles may retain administrator username/key path references, never secret key material.

use super::admin::{self, AdminRequest};
use super::artifact::{UploadMetadata, prepare_upload};
use super::model::{AdminCredentials, HostProfile, HostProfileName, ssh_target, validate_ssh_user};
use super::paths::{DevPaths, secure_dir, secure_file, verify_private_key_permissions};
use super::registry::HostRegistry;
use crate::app::AppName;
use crate::deploy_keys::DeployIdentityName;
use crate::deployment::{ArtifactName, read_checksum_file};
use crate::error::{Result, RipuhError, io_error};
use crate::platform::HostPlatform;
use crate::util::command::{CommandOutput, CommandRunner, CommandSpec};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Copy)]
enum ConfigAction<'a> { Register { environment: Option<&'a [u8]> }, Edit, Preflight { edit: bool, environment: Option<&'a [u8]> } }

#[derive(Clone, Debug, Default)]
pub struct AdminAccess {
    pub ssh_host: Option<String>,
    pub user: Option<String>,
    pub identity: Option<PathBuf>,
    pub port: Option<u16>,
    pub no_stored_credentials: bool,
    /// Guided bootstrap uses a direct endpoint and pinned host trust.
    pub direct: bool,
}

impl AdminAccess {
    /// CLI overrides are invocation-local. An explicit SSH alias is a different
    /// endpoint selector; do not send a stored key to that alias implicitly.
    pub fn resolve(&self, profile: &HostProfile) -> Result<Self> {
        let mut resolved = self.clone();
        let stored = profile
            .credentials
            .admin
            .as_ref()
            .filter(|_| !self.no_stored_credentials && self.ssh_host.is_none());
        if let Some(stored) = stored {
            resolved.user = resolved.user.or_else(|| Some(stored.user.clone()));
            resolved.identity = resolved.identity.or_else(|| Some(stored.identity.clone()));
        }
        resolved.target(profile)?;
        if resolved.port == Some(0) {
            return Err(RipuhError::Validation(
                "administrator SSH port must not be zero".to_owned(),
            ));
        }
        // Missing or insecure keys must fail locally rather than fall back to other auth.
        if let Some(key) = &resolved.identity {
            super::credentials::verify_admin_key(key)?;
        }
        Ok(resolved)
    }

    fn target(&self, profile: &HostProfile) -> Result<String> {
        if let Some(alias) = &self.ssh_host {
            if self.user.is_some() {
                return Err(RipuhError::Validation(
                    "use either --admin-user or --admin-ssh-host, not both".to_owned(),
                ));
            }
            validate_ssh_alias(alias)?;
            return Ok(alias.clone());
        }

        let user = self.user.as_deref().ok_or_else(|| {
            RipuhError::Validation(
                "provide --admin-user or --admin-ssh-host, or store administrator credentials"
                    .to_owned(),
            )
        })?;
        validate_ssh_user(user)?;
        Ok(ssh_target(user, &profile.host))
    }

    fn with_identity(&self, spec: CommandSpec) -> CommandSpec {
        let spec = if self.direct { super::bootstrap::direct_ssh(spec, false) } else { spec };
        match &self.identity {
            Some(key) => spec.arg("-i").arg(key.as_os_str()).args([
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "PreferredAuthentications=publickey",
                "-o",
                "PasswordAuthentication=no",
                "-o",
                "KbdInteractiveAuthentication=no",
            ]),
            None => spec,
        }
    }

    fn port_override(&self, profile: &HostProfile) -> Option<u16> {
        if self.ssh_host.is_some() {
            self.port
        } else {
            Some(self.port.unwrap_or(profile.port))
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RemoteModules {
    pub nginx: bool,
    pub auto_tls: bool,
    pub tls_email: Option<String>,
    pub cloudflare_credentials: Option<PathBuf>,
}

impl RemoteModules {
    fn validated(&self) -> Result<Self> {
        let mut value = self.clone();
        if value.cloudflare_credentials.is_some() && (value.nginx || value.auto_tls || value.tls_email.is_some()) {
            return Err(RipuhError::Validation("Cloudflare credentials conflict with Nginx/Certbot options".into()));
        }
        if value.auto_tls {
            value.nginx = true;
            let email = value.tls_email.as_deref().ok_or_else(|| {
                RipuhError::Validation("auto TLS requires an ACME email".to_owned())
            })?;
            crate::edge::validate_email(email)?;
        }
        Ok(value)
    }
}

/// Optional installation settings for a remote bootstrap. Admin access is supplied separately
/// and is never implicitly persisted in a host profile.
#[derive(Clone, Debug, Default)]
pub struct InitOptions<'a> {
    pub server_package: Option<&'a Path>,
    pub skip_system_upgrade: bool,
    pub modules: RemoteModules,
}

pub struct RipuhDev<'a, R: CommandRunner> {
    runner: &'a R,
    paths: DevPaths,
    registry: HostRegistry,
}

impl<'a, R: CommandRunner> RipuhDev<'a, R> {
    pub fn new(runner: &'a R, paths: DevPaths) -> Self {
        let registry = HostRegistry::new(paths.clone());
        Self {
            runner,
            paths,
            registry,
        }
    }

    pub fn paths(&self) -> &DevPaths {
        &self.paths
    }

    pub fn hosts(&self) -> Result<Vec<HostProfile>> {
        self.registry.list()
    }

    pub fn host(&self, name: &HostProfileName) -> Result<HostProfile> {
        self.registry.load(name)
    }

    pub fn store_credentials(
        &self,
        name: &HostProfileName,
        user: String,
        identity: &Path,
    ) -> Result<()> {
        validate_ssh_user(&user)?;
        let mut profile = self.registry.load(name)?;
        let identity = identity
            .canonicalize()
            .map_err(|error| io_error(identity, error))?;
        super::credentials::verify_admin_key(&identity)?;
        profile.credentials.admin = Some(AdminCredentials { user, identity });
        self.registry.save(&profile)
    }

    pub fn forget_credentials(&self, name: &HostProfileName) -> Result<()> {
        let mut profile = self.registry.load(name)?;
        profile.credentials.admin = None;
        self.registry.save(&profile)
    }

    /// Probe the remote administrator SSH endpoint and cache the discovered host platform.
    ///
    /// Linux is tested first because `uname` is side-effect free. A failed Linux probe is
    /// followed by Windows `ver`; callers get an explicit platform result rather than making
    /// operating-system guesses elsewhere in the workstation workflow.
    pub fn probe_platform(
        &self,
        name: &HostProfileName,
        admin: &AdminAccess,
    ) -> Result<HostPlatform> {
        let mut profile = self.registry.load(name)?;
        let admin = &admin.resolve(&profile)?;

        let linux = self.admin_output(&profile, admin, "uname -s")?;
        reject_ssh_transport_failure(&linux)?;
        let platform = if linux.is_success() {
            HostPlatform::parse_probe(&linux.stdout_string())?
        } else {
            let windows = self.admin_output(&profile, admin, "cmd.exe /d /c ver")?;
            reject_ssh_transport_failure(&windows)?;
            if !windows.is_success() {
                return Err(RipuhError::UnsupportedPlatform(format!(
                    "remote host '{}' answered neither the Linux nor Windows platform probe",
                    profile.host
                )));
            }
            HostPlatform::parse_probe(&windows.stdout_string())?
        };

        if profile.platform != Some(platform) {
            profile.runtime = None;
        }
        profile.platform = Some(platform);
        self.registry.save(&profile)?;
        Ok(platform)
    }

    /// Resolve administrative credentials without requiring a platform probe.
    fn administrator_credentials(&self, host: &HostProfileName, admin: &AdminAccess) -> Result<(HostProfile, AdminAccess)> {
        let profile = self.registry.load(host)?;
        let admin = admin.resolve(&profile)?;
        if admin.user.as_deref() == Some(profile.deploy_user.as_str()) {
            return Err(RipuhError::Validation("administrative operations cannot use the restricted deployment user".to_owned()));
        }
        if let Some(key) = &admin.identity {
            // Do not implicitly repurpose any RIPUH-owned deployment key.
            let key = key.canonicalize().map_err(|error| io_error(key, error))?;
            if let Ok(keys) = self.paths.keys_dir.canonicalize() {
                if key.starts_with(keys) {
                    return Err(RipuhError::Validation("administrative operations cannot use a RIPUH deployment key".to_owned()));
                }
            }
        }
        Ok((profile, admin))
    }

    /// Typed requests require platform detection; an interactive shell does not.
    fn administration_target(&self, host: &HostProfileName, access: &AdminAccess) -> Result<(HostProfile, AdminAccess)> {
        let (profile, admin) = self.administrator_credentials(host, access)?;
        let platform = if let Some(platform) = profile.platform.filter(|_| admin.ssh_host.is_none() && admin.port.is_none()) {
            platform
        } else {
            let spec = self.administration_spec(&profile, &admin, "uname -s", false)?;
            let output = self.runner.run(&spec)?;
            admin::check_transport(&output)?;
            if output.is_success() {
                HostPlatform::parse_probe(&output.stdout_string())?
            } else {
                let spec = self.administration_spec(&profile, &admin, "cmd.exe /d /c ver", false)?;
                let output = admin::check_output(self.runner.run(&spec)?)?;
                HostPlatform::parse_probe(&output.stdout_string())?
            }
        };
        admin::require_linux(platform)?;
        Ok((profile, admin))
    }

    fn administrator_ssh_spec(&self, profile: &HostProfile, admin: &AdminAccess, tty: bool, shell: bool) -> Result<CommandSpec> {
        // Do not accept an SSH username embedded in a profile's host field.
        if profile.host.contains('@') || profile.host.starts_with('-') {
            return Err(RipuhError::Validation("invalid administrator host endpoint".to_owned()));
        }
        let mut spec = CommandSpec::new("ssh").env("LC_ALL", "C").args([
            if tty { "-tt" } else { "-T" },
            "-o", "StrictHostKeyChecking=ask",
            "-o", "ControlPath=none",
            "-o", "ControlMaster=no",
            "-o", "ForwardAgent=no",
            "-o", "ForwardX11=no",
            "-o", "Tunnel=no",
            "-o", "ClearAllForwardings=yes",
            "-o", "PermitLocalCommand=no",
            "-o", "ConnectTimeout=10",
            "-o", "ServerAliveInterval=15",
            "-o", "ServerAliveCountMax=3",
        ]);
        if let Some(port) = admin.port_override(profile) {
            spec = spec.arg("-p").arg(port.to_string());
        }
        if shell {
            // Override local SSH config that would suppress a login shell. Older
            // Windows OpenSSH clients do not recognise the newer option names.
            spec = spec.args([
                "-o", "IgnoreUnknown=SessionType,ForkAfterAuthentication,StdinNull",
                "-o", "RemoteCommand=none",
                "-o", "SessionType=default",
                "-o", "ForkAfterAuthentication=no",
                "-o", "StdinNull=no",
            ]);
        }
        Ok(admin.with_identity(spec).arg("--").arg(admin.target(profile)?))
    }

    fn administration_spec(&self, profile: &HostProfile, admin: &AdminAccess, remote: &str, tty: bool) -> Result<CommandSpec> {
        Ok(self.administrator_ssh_spec(profile, admin, tty, false)?.arg(remote))
    }

    /// Open the administrator's ordinary login shell, not an elevated shell.
    /// No remote command, platform probe or sudo preflight is necessary.
    pub fn admin_shell(&self, host: &HostProfileName, access: &AdminAccess) -> Result<()> {
        let (profile, admin) = self.administrator_credentials(host, access)?;
        let spec = self.administrator_ssh_spec(&profile, &admin, true, true)?;
        // Inherit the terminal unmodified for OpenSSH's interactive session.
        let output = self.runner.run_passthrough(&spec)?;
        match output.code {
            Some(0) => Ok(()),
            Some(code) => Err(RipuhError::RemoteAdministration { code, message: format!("SSH session exited with status {code}") }),
            None => Err(RipuhError::RemoteAdministration { code: 130, message: "SSH session interrupted".into() }),
        }
    }

    /// Run the host's native environment editor in an unprivileged SSH terminal.
    /// Secret contents remain in a private draft on the host, not in workstation
    /// captures or shell arguments. The native command elevates only file operations.
    pub fn edit_environment(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, restart_now: bool) -> Result<()> {
        admin::validate_app_scope(app)?;
        let (profile, admin) = self.administration_target(host, access)?;
        let mut args = vec![app.to_string(), "env".into(), "edit".into()];
        if restart_now { args.push("--restart-now".into()); }
        let command = admin::linux_command(&args, false, false);
        let spec = self.administration_spec(&profile, &admin, &command, true)?;
        admin::check_output(self.runner.run_streaming(&spec)?)?;
        Ok(())
    }

    /// Stream a typed administrative request directly to the operator. No shell
    /// strings, application files or credentials are accepted from the CLI here.
    pub fn administer(&self, host: &HostProfileName, access: &AdminAccess, request: &AdminRequest, interactive: bool) -> Result<()> {
        let tty = interactive && request.needs_elevation();
        let command = request.command(tty)?;
        let (profile, admin) = self.administration_target(host, access)?;
        let spec = self.administration_spec(&profile, &admin, &command, tty)?;
        admin::check_output(self.runner.run_streaming(&spec)?)?;
        Ok(())
    }

    /// Upgrade an existing Ubuntu installation using the same distribution installer.
    /// Do not regenerate/import keys, modify the saved profile or upgrade the OS.
    pub fn update_server(&self, host: &HostProfileName, access: &AdminAccess, package: &Path, interactive: bool) -> Result<()> {
        let package = self.resolve_server_package(Some(package))?;
        let (profile, admin) = self.administrator_credentials(host, access)?;
        if profile.platform == Some(HostPlatform::Windows) && admin.ssh_host.is_none() && admin.port.is_none() {
            admin::require_linux(HostPlatform::Windows)?;
        }
        // Verify the actual endpoint and architecture even when a cached runtime exists.
        let probe = self.administration_spec(&profile, &admin,
            "set -e; test -x /usr/local/bin/ripuh; uname -sm; . /etc/os-release; printf '%s\\n' \"$ID\"", false)?;
        let output = admin::check_output(self.runner.run(&probe)?)?.stdout_string();
        let runtime = match output.lines().collect::<Vec<_>>().as_slice() {
            ["Linux x86_64", "ubuntu"] => "linux-x64",
            ["Linux aarch64", "ubuntu"] => "linux-arm64",
            _ => return Err(RipuhError::UnsupportedPlatform("update requires an existing RIPUH installation on Ubuntu x64/arm64".into())),
        };
        let version = super::bootstrap::inspect_bootstrap_package(&package, runtime)?;
        let digest = sha256_file(&package)?;
        let directory = format!("/tmp/ripuh-update.{}", Uuid::new_v4().simple());
        let mkdir = format!("umask 077; mkdir -m 700 -- {}", admin::quote(&directory));
        let spec = self.administration_spec(&profile, &admin, &mkdir, false)?;
        admin::check_output(self.runner.run(&spec)?)?;
        println!("Updating {host} to RIPUH {version} ({runtime})");
        let result = (|| -> Result<()> {
            self.admin_scp(&profile, &admin, &package, &format!("{directory}/server.tar.gz"))?;
            let sudo = if interactive { "sudo" } else { "sudo -n" };
            let command = format!("set -e; cd {}; printf '%s  server.tar.gz\\n' '{}' | sha256sum -c -; mkdir package; tar -xzf server.tar.gz -C package --strip-components=1; cd package; {sudo} -v || exit 77; exec {sudo} -- ./INSTALL --skip-system-upgrade --non-interactive", admin::quote(&directory), digest);
            let spec = self.administration_spec(&profile, &admin, &command, interactive)?;
            admin::check_output(self.runner.run_streaming(&spec)?)?;
            Ok(())
        })();
        let cleanup = format!("rm -rf -- {}", admin::quote(&directory));
        let spec = self.administration_spec(&profile, &admin, &cleanup, false)?;
        let cleaned = self.runner.run(&spec).and_then(admin::check_output);
        if cleaned.is_err() { eprintln!("warning: remote update cleanup failed; remove {directory} on the server"); }
        result?;
        cleaned.map(|_| ())
    }

    /// Import a tunnel credential through the administrator channel. The secret is
    /// transferred over stdin into a private staging directory, never shell argv.
    pub fn install_cloudflare(&self, host: &HostProfileName, access: &AdminAccess, source: &Path, interactive: bool) -> Result<()> {
        let bytes = crate::edge::read_tunnel_credentials(source)?;
        let (profile, admin) = self.administration_target(host, access)?;
        let directory = format!("/tmp/ripuh-cloudflare.{}", Uuid::new_v4().simple());
        let file = format!("{directory}/tunnel.json");
        let mkdir = format!("umask 077; mkdir -m 700 -- {}", admin::quote(&directory));
        let spec = self.administration_spec(&profile, &admin, &mkdir, false)?;
        admin::check_output(self.runner.run(&spec)?)?;
        let result = (|| -> Result<()> {
            let write = format!("umask 077; set -C; cat > {}", admin::quote(&file));
            let spec = self.administration_spec(&profile, &admin, &write, false)?.stdin_bytes(bytes);
            admin::check_output(self.runner.run(&spec)?)?;
            let args = vec!["edge".into(), "install".into(), "cloudflare".into(), "--credentials".into(), file.clone()];
            let command = admin::linux_command(&args, true, interactive);
            let spec = self.administration_spec(&profile, &admin, &command, interactive)?;
            admin::check_output(self.runner.run_streaming(&spec)?)?;
            Ok(())
        })();
        let cleanup = (|| -> Result<()> {
            let command = format!("rm -f -- {} && rmdir -- {}", admin::quote(&file), admin::quote(&directory));
            let spec = self.administration_spec(&profile, &admin, &command, false)?;
            admin::check_output(self.runner.run(&spec)?)?;
            Ok(())
        })();
        if cleanup.is_err() {
            eprintln!("warning: private tunnel credential staging cleanup failed; remove {directory} on the host");
        }
        result?;
        cleanup.map_err(|_| RipuhError::Message("Cloudflare installation succeeded but private credential staging cleanup failed".into()))
    }

    /// Machine-readable capture for the upcoming editor/preflight workflows.
    /// Never allocate a PTY or capture a long-running/mutating operation.
    pub fn capture_administration(&self, host: &HostProfileName, access: &AdminAccess, request: &AdminRequest) -> Result<CommandOutput> {
        if !request.can_capture() {
            return Err(RipuhError::Validation("this administrative operation requires streaming output".to_owned()));
        }
        let command = request.command(false)?;
        let (profile, admin) = self.administration_target(host, access)?;
        let spec = self.administration_spec(&profile, &admin, &command, false)?;
        admin::check_output(self.runner.run(&spec)?)
    }

    /// Transfer an operator-selected TOML to a private remote directory,
    /// register through the native server CLI, and clean up. Higher-level
    /// interactive callers use preflight_registration and commit_registration.
    pub fn register_from_config(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, source: &Path, interactive: bool) -> Result<()> {
        admin::validate_app_scope(app)?;
        let metadata = fs::metadata(source).map_err(|error| io_error(source, error))?;
        if !metadata.is_file() || metadata.len() > 1024 * 1024 {
            return Err(RipuhError::Validation("configuration must be a regular file no larger than 1 MiB".to_owned()));
        }
        // Read a bounded snapshot before connecting, rather than re-opening a
        // potentially changed path during transfer. No local temp copy is made.
        let mut bytes = Vec::new();
        fs::File::open(source).map_err(|error| io_error(source, error))?.take(1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|error| io_error(source, error))?;
        if bytes.len() > 1024 * 1024 {
            return Err(RipuhError::Validation("configuration exceeds 1 MiB".to_owned()));
        }
        self.transfer_config(host, access, app, &bytes, ConfigAction::Register { environment: None }, interactive)?;
        Ok(())
    }

    pub fn preflight_config(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, bytes: &[u8], edit: bool) -> Result<CommandOutput> {
        self.transfer_config(host, access, app, bytes, ConfigAction::Preflight { edit, environment: None }, false)
    }

    pub fn commit_config(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, bytes: &[u8], edit: bool, interactive: bool) -> Result<()> {
        let action = if edit { ConfigAction::Edit } else { ConfigAction::Register { environment: None } };
        self.transfer_config(host, access, app, bytes, action, interactive)?;
        Ok(())
    }

    pub fn preflight_registration(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, bytes: &[u8], environment: Option<&[u8]>) -> Result<CommandOutput> {
        self.transfer_config(host, access, app, bytes, ConfigAction::Preflight { edit: false, environment }, false)
    }

    pub fn commit_registration(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, bytes: &[u8], environment: Option<&[u8]>, interactive: bool) -> Result<()> {
        self.transfer_config(host, access, app, bytes, ConfigAction::Register { environment }, interactive)?;
        Ok(())
    }

    // A preflight and a commit are separate requests: the latter must revalidate
    // its private snapshot under the server locks. SSH loss can leave staging behind.
    fn transfer_config(&self, host: &HostProfileName, access: &AdminAccess, app: &AppName, bytes: &[u8], action: ConfigAction<'_>, interactive: bool) -> Result<CommandOutput> {
        admin::validate_app_scope(app)?;
        if bytes.len() > 1024 * 1024 {
            return Err(RipuhError::Validation("configuration exceeds 1 MiB".to_owned()));
        }
        let (profile, admin) = self.administration_target(host, access)?;
        let directory = format!("/tmp/ripuh-admin.{}", Uuid::new_v4().simple());
        let file = format!("{directory}/app.toml");
        let environment_file = format!("{directory}/app.env");
        let environment = match action {
            ConfigAction::Register { environment } | ConfigAction::Preflight { environment, .. } => environment,
            ConfigAction::Edit => None,
        };
        if let Some(bytes) = environment {
            let text = std::str::from_utf8(bytes).map_err(|_| RipuhError::Validation("environment must be UTF-8".into()))?;
            crate::app::validate_environment_input(text)?;
        }
        let mkdir = format!("umask 077; mkdir -m 700 -- {}", admin::quote(&directory));
        let spec = self.administration_spec(&profile, &admin, &mkdir, false)?;
        admin::check_output(self.runner.run(&spec)?)?;
        // Only clean up a directory that this operation successfully created.
        let result = (|| -> Result<CommandOutput> {
            let digest = format!("{:x}", Sha256::digest(bytes));
            let write = format!("umask 077; set -C; cat > {path} && printf '%s  %s\\n' {digest} {path} | sha256sum -c --status", path = admin::quote(&file), digest = admin::quote(&digest));
            let spec = self.administration_spec(&profile, &admin, &write, false)?.stdin_bytes(bytes.to_vec());
            admin::check_output(self.runner.run(&spec)?)?;
            let (verb, capture, edit) = match action {
                ConfigAction::Register { .. } => ("add", false, false),
                ConfigAction::Edit => ("configure", false, false),
                ConfigAction::Preflight { edit, .. } => ("preflight", true, edit),
            };
            let mut args = vec![verb.to_owned(), app.to_string(), "--from".to_owned(), file];
            if edit { args.push("--edit".into()); }
            if let Some(bytes) = environment {
                let digest = format!("{:x}", Sha256::digest(bytes));
                let write = format!("umask 077; set -C; cat > {path} && printf '%s  %s\\n' {digest} {path} | sha256sum -c --status", path = admin::quote(&environment_file), digest = admin::quote(&digest));
                let spec = self.administration_spec(&profile, &admin, &write, false)?.stdin_bytes(bytes.to_vec());
                admin::check_output(self.runner.run(&spec)?)?;
                args.extend(["--environment-from".into(), environment_file.clone()]);
            }
            let command = admin::linux_command(&args, !capture, interactive && !capture);
            let spec = self.administration_spec(&profile, &admin, &command, interactive && !capture)?;
            let output = if capture { self.runner.run(&spec)? } else { self.runner.run_streaming(&spec)? };
            if capture && !output.is_success() { eprintln!("{}", output.stderr_string()); }
            admin::check_output(output)
        })();
        let cleanup = (|| -> Result<()> {
            let command = format!("rm -f -- {}/app.toml {}/app.env && rmdir -- {}", admin::quote(&directory), admin::quote(&directory), admin::quote(&directory));
            let spec = self.administration_spec(&profile, &admin, &command, false)?;
            admin::check_output(self.runner.run(&spec)?)?;
            Ok(())
        })();
        if cleanup.is_err() {
            eprintln!("warning: remote administrative temporary directory cleanup failed: {directory}; inspect/remove it on the server");
        }
        let output = result?;
        cleanup.map_err(|_| RipuhError::Message("configuration operation succeeded but remote temporary cleanup failed".to_owned()))?;
        Ok(output)
    }

    pub fn add_host(
        &self,
        name: &HostProfileName,
        host: String,
        port: u16,
        identity: &DeployIdentityName,
    ) -> Result<HostProfile> {
        if self.paths.host_file(name).exists() {
            return Err(RipuhError::Message(format!(
                "host profile '{name}' already exists"
            )));
        }
        let profile = HostProfile::new(name, host, port, identity)?;
        self.registry.save(&profile)?;
        Ok(profile)
    }

    pub fn remove_host(&self, name: &HostProfileName, purge_keys: bool) -> Result<()> {
        self.registry.remove(name)?;
        if purge_keys {
            let dir = self.paths.host_keys_dir(name);
            if dir.exists() {
                fs::remove_dir_all(&dir).map_err(|err| io_error(&dir, err))?;
            }
        }
        Ok(())
    }

    pub fn create_identity(
        &self,
        host: &HostProfileName,
        identity: &DeployIdentityName,
    ) -> Result<PathBuf> {
        self.registry.load(host)?;
        self.create_identity_unchecked(host, identity)
    }

    fn create_identity_unchecked(
        &self,
        host: &HostProfileName,
        identity: &DeployIdentityName,
    ) -> Result<PathBuf> {
        self.paths.ensure()?;
        let dir = self.paths.host_keys_dir(host);
        secure_dir(&dir)?;
        let private = self.paths.private_key(host, identity);
        let public = self.paths.public_key(host, identity);
        if private.exists() || public.exists() {
            return Err(RipuhError::Message(format!(
                "deployment identity '{identity}' already exists locally for '{host}'"
            )));
        }

        let comment = format!("ripuh:{}:{}", host.as_str(), identity.as_str());
        let spec = CommandSpec::new("ssh-keygen")
            .args(["-t", "ed25519", "-N", ""])
            .args(["-C", comment.as_str(), "-f"])
            .arg(private.as_os_str());
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;

        secure_file(&private)?;
        verify_private_key_permissions(&private)?;
        Ok(private)
    }

    pub fn ensure_identity(
        &self,
        host: &HostProfileName,
        identity: &DeployIdentityName,
    ) -> Result<PathBuf> {
        let private = self.paths.private_key(host, identity);
        let public = self.paths.public_key(host, identity);
        if private.is_file() && public.is_file() {
            verify_private_key_permissions(&private)?;
            return Ok(private);
        }
        if private.exists() || public.exists() {
            return Err(RipuhError::Validation(format!(
                "deployment identity '{identity}' for '{host}' is incomplete; both private and \
                 public key files must exist"
            )));
        }
        self.create_identity_unchecked(host, identity)
    }

    pub fn list_identities(&self, host: &HostProfileName) -> Result<Vec<DeployIdentityName>> {
        self.registry.load(host)?;
        let dir = self.paths.host_keys_dir(host);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(io_error(&dir, err)),
        };

        let mut identities = Vec::new();
        for entry in entries {
            let path = entry.map_err(|err| io_error(&dir, err))?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("pub") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|value| value.to_str()) {
                identities.push(DeployIdentityName::parse(stem.to_owned())?);
            }
        }
        identities.sort();
        Ok(identities)
    }

    pub fn remove_identity(
        &self,
        host: &HostProfileName,
        identity: &DeployIdentityName,
    ) -> Result<()> {
        self.registry.load(host)?;
        let private = self.paths.private_key(host, identity);
        let public = self.paths.public_key(host, identity);
        if !private.exists() && !public.exists() {
            return Err(RipuhError::Message(format!(
                "deployment identity '{identity}' does not exist locally for '{host}'"
            )));
        }
        if private.exists() {
            fs::remove_file(&private).map_err(|err| io_error(&private, err))?;
        }
        if public.exists() {
            fs::remove_file(&public).map_err(|err| io_error(&public, err))?;
        }
        Ok(())
    }

    pub fn init(
        &self,
        name: &HostProfileName,
        host: String,
        port: u16,
        identity: &DeployIdentityName,
        admin: &AdminAccess,
        options: InitOptions<'_>,
    ) -> Result<()> {
        let mut profile = if self.paths.host_file(name).exists() {
            let profile = self.registry.load(name)?;
            if profile.host != host || profile.port != port {
                return Err(RipuhError::Validation(format!(
                    "existing profile '{name}' points to {}:{}",
                    profile.host, profile.port
                )));
            }
            profile
        } else {
            HostProfile::new(name, host, port, identity)?
        };

        profile.default_identity = identity.as_str().to_owned();
        self.init_prepared(profile, admin, options)
    }

    /// Install using an in-memory profile. Only publish after restricted access succeeds.
    pub fn init_prepared(&self, profile: HostProfile, admin: &AdminAccess, mut options: InitOptions<'_>) -> Result<()> {
        profile.validate()?;
        options.modules = options.modules.validated()?;
        let tunnel = options.modules.cloudflare_credentials.as_deref().map(crate::edge::read_tunnel_credentials).transpose()?;
        let name = HostProfileName::parse(profile.name.clone())?;
        let identity = profile.default_identity()?;
        if self.paths.host_file(&name).exists() {
            let existing = self.registry.load(&name)?;
            if existing.host != profile.host || existing.port != profile.port {
                return Err(RipuhError::Validation(format!("existing profile '{name}' points to a different endpoint")));
            }
        }
        let admin = admin.resolve(&profile)?;
        let package = self.resolve_server_package(options.server_package)?;
        self.ensure_identity(&name, &identity)?;
        self.bootstrap_remote(&name, &profile, &identity, &admin, (&package, tunnel), &options)?;
        self.test_profile(&profile, &identity, admin.direct)?;
        self.registry.save(&profile)
    }

    pub fn authorise(
        &self,
        host: &HostProfileName,
        identity: Option<&DeployIdentityName>,
        admin: &AdminAccess,
    ) -> Result<()> {
        let profile = self.registry.load(host)?;
        let admin = &admin.resolve(&profile)?;
        let identity = resolve_identity(&profile, identity)?;
        self.ensure_identity(host, &identity)?;

        let public = self.paths.public_key(host, &identity);
        let remote_tmp = format!("/tmp/ripuh-authorise.{}", Uuid::new_v4().simple());
        self.admin_mkdir(&profile, admin, &remote_tmp)?;
        let result: Result<()> = (|| -> Result<()> {
            self.admin_scp(
                &profile,
                admin,
                &public,
                &format!("{remote_tmp}/deploy.pub"),
            )?;
            let command = format!(
                "/usr/local/bin/ripuh deploy-keys add {} {}/deploy.pub",
                identity.as_str(),
                remote_tmp
            );
            self.admin_command(&profile, admin, &command, true)
        })();
        let _ = self.admin_command(&profile, admin, &format!("rm -rf {remote_tmp}"), false);
        result?;
        self.test(host, Some(&identity))
    }

    pub fn unauthorise(
        &self,
        host: &HostProfileName,
        identity: Option<&DeployIdentityName>,
        admin: &AdminAccess,
    ) -> Result<()> {
        let profile = self.registry.load(host)?;
        let admin = &admin.resolve(&profile)?;
        let identity = resolve_identity(&profile, identity)?;
        let command = format!(
            "/usr/local/bin/ripuh deploy-keys remove {}",
            identity.as_str()
        );
        self.admin_command(&profile, admin, &command, true)
    }

    pub fn test(
        &self,
        host: &HostProfileName,
        identity: Option<&DeployIdentityName>,
    ) -> Result<()> {
        let profile = self.registry.load(host)?;
        let identity = resolve_identity(&profile, identity)?;
        self.test_profile(&profile, &identity, false)
    }

    fn test_profile(&self, profile: &HostProfile, identity: &DeployIdentityName, direct: bool) -> Result<()> {
        let host = HostProfileName::parse(profile.name.clone())?;
        let key = self.paths.private_key(&host, identity);
        verify_private_key_permissions(&key)?;
        let target = ssh_target(&profile.deploy_user, &profile.host);
        let spec = CommandSpec::new("sftp");
        let spec = if direct { super::bootstrap::direct_ssh(spec, false) } else { spec };
        let spec = spec
            .arg("-q")
            .arg("-P")
            .arg(profile.port.to_string())
            .arg("-i")
            .arg(key.as_os_str())
            .args(["-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes", "-b", "-"])
            .arg(target.as_str())
            .stdin_bytes(b"pwd\nls /incoming\nquit\n".to_vec());
        self.runner.run(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    /// Prepare ordinary or canonical input locally, then use restricted ingress.
    pub fn upload_application(
        &self,
        host: &HostProfileName,
        app: &AppName,
        input: &Path,
        stdin: &mut impl Read,
        metadata: &UploadMetadata,
        identity: Option<&DeployIdentityName>,
    ) -> Result<ArtifactName> {
        let profile = self.registry.load(host)?;
        let prepared = prepare_upload(&self.paths, &profile, app, input, stdin, metadata)?;
        self.upload_for_profile(host, &profile, prepared.path(), identity)
    }

    /// Upload archive/checksum first and the ready marker last.
    ///
    /// The ready marker is the server's only completion signal. A partial SCP transfer can
    /// therefore never be mistaken for a deployable artifact.
    pub fn upload(
        &self,
        host: &HostProfileName,
        artifact: &Path,
        identity: Option<&DeployIdentityName>,
    ) -> Result<ArtifactName> {
        let profile = self.registry.load(host)?;
        self.upload_for_profile(host, &profile, artifact, identity)
    }

    fn upload_for_profile(
        &self,
        host: &HostProfileName,
        profile: &HostProfile,
        artifact: &Path,
        identity: Option<&DeployIdentityName>,
    ) -> Result<ArtifactName> {
        let identity = resolve_identity(profile, identity)?;
        let key = self.paths.private_key(host, &identity);
        verify_private_key_permissions(&key)?;

        let artifact = artifact
            .canonicalize()
            .map_err(|err| io_error(artifact, err))?;
        if !artifact.is_file() {
            return Err(RipuhError::Validation(format!(
                "artifact is not a regular file: {}",
                artifact.display()
            )));
        }

        let parsed = ArtifactName::from_archive_path(&artifact)?;
        let digest = sha256_file(&artifact)?;
        let sidecar = PathBuf::from(format!("{}.sha256", artifact.display()));
        if sidecar.is_file() {
            let expected = read_checksum_file(&sidecar)?;
            if expected.to_ascii_lowercase() != digest {
                return Err(RipuhError::Validation(format!(
                    "checksum sidecar does not match {}",
                    artifact.display()
                )));
            }
        }

        let sidecars = tempfile::Builder::new().prefix("upload-sidecars-").tempdir_in(&self.paths.root)?;
        secure_dir(sidecars.path())?;
        let temp_checksum = sidecars.path().join("checksum.sha256");
        let temp_ready = sidecars.path().join("ready");
        let archive_name = artifact
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| RipuhError::Validation("artifact filename is not UTF-8".to_owned()))?;
        fs::write(&temp_checksum, format!("{digest}  {archive_name}\n"))
            .map_err(|err| io_error(&temp_checksum, err))?;
        fs::write(&temp_ready, b"").map_err(|err| io_error(&temp_ready, err))?;

        let target = ssh_target(&profile.deploy_user, &profile.host);
        self.deploy_scp(profile, &key, &artifact, &format!("{target}:/incoming/payloads/{archive_name}"))?;
        self.deploy_scp(profile, &key, &temp_checksum, &format!("{target}:/incoming/payloads/{archive_name}.sha256"))?;
        self.deploy_scp(profile, &key, &temp_ready, &format!("{target}:/incoming/ready/{}.ready", parsed.base()))?;
        Ok(parsed)
    }

    fn deploy_scp(
        &self,
        profile: &HostProfile,
        key: &Path,
        source: &Path,
        destination: &str,
    ) -> Result<()> {
        let spec = CommandSpec::new("scp")
            .arg("-P")
            .arg(profile.port.to_string())
            .arg("-i")
            .arg(key.as_os_str())
            .args(["-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes"])
            .arg(source.as_os_str())
            .arg(destination);
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn resolve_server_package(&self, explicit: Option<&Path>) -> Result<PathBuf> {
        if let Some(path) = explicit {
            return path.canonicalize().map_err(|err| io_error(path, err));
        }

        let mut roots = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd.join("dist"));
        }
        if let Ok(executable) = std::env::current_exe() {
            if let Some(parent) = executable.parent() {
                roots.push(parent.join("dist"));
                if let Some(grandparent) = parent.parent() {
                    roots.push(grandparent.join("dist"));
                }
            }
        }

        let mut candidates = Vec::new();
        for root in roots {
            collect_server_packages(&root, 0, &mut candidates);
        }
        candidates.sort();
        candidates.pop().ok_or_else(|| {
            RipuhError::Message(
                "no RIPUH Linux server package found; build one with \
                 `python3 scripts/package_release.py` or pass --server-package"
                    .to_owned(),
            )
        })
    }

    fn bootstrap_remote(
        &self,
        host_name: &HostProfileName,
        profile: &HostProfile,
        identity: &DeployIdentityName,
        admin: &AdminAccess,
        input: (&Path, Option<Vec<u8>>),
        options: &InitOptions<'_>,
    ) -> Result<()> {
        let (package, tunnel) = input;
        let has_tunnel = tunnel.is_some();
        let modules = &options.modules;
        if !package.is_file() {
            return Err(RipuhError::Message(format!(
                "server package is missing: {}",
                package.display()
            )));
        }

        let digest = sha256_file(package)?;
        let sidecar = PathBuf::from(format!("{}.sha256", package.display()));
        if sidecar.is_file() {
            let expected = read_checksum_file(&sidecar)?;
            if expected != digest {
                return Err(RipuhError::Validation(format!(
                    "server package checksum sidecar does not match {}",
                    package.display()
                )));
            }
        }

        let public = self.paths.public_key(host_name, identity);
        let remote_tmp = format!("/tmp/ripuh-bootstrap.{}", Uuid::new_v4().simple());
        self.admin_mkdir(profile, admin, &remote_tmp)?;

        let result: Result<()> = (|| -> Result<()> {
            self.admin_scp(
                profile,
                admin,
                package,
                &format!("{remote_tmp}/server.tar.gz"),
            )?;
            self.admin_scp(profile, admin, &public, &format!("{remote_tmp}/deploy.pub"))?;

            let mut install_args = vec![format!("--deploy-identity {}", identity.as_str())];
            if let Some(bytes) = tunnel {
                let write = format!("umask 077; set -C; cat > {remote_tmp}/tunnel.json");
                let spec = self.administration_spec(profile, admin, &write, false)?.stdin_bytes(bytes);
                admin::check_output(self.runner.run(&spec)?)?;
                install_args.push("--cloudflare-credentials ../tunnel.json".into());
            }
            if options.skip_system_upgrade {
                install_args.push("--skip-system-upgrade".to_owned());
            }
            if modules.nginx {
                install_args.push("--nginx".to_owned());
            }
            if modules.auto_tls {
                install_args.push("--auto-tls".to_owned());
                let email = modules.tls_email.as_deref().ok_or_else(|| {
                    RipuhError::Message(
                        "auto-tls bootstrap reached execution without a validated email".to_owned(),
                    )
                })?;
                install_args.push(format!("--email {email}"));
            }

            // All interpolated values are generated paths or validated domain values. The
            // remote shell is used here only because bootstrap must unpack a not-yet-installed
            // server package before RIPUH exists on the target.
            let command = format!(
                "set -e; cd {remote_tmp}; printf '%s  server.tar.gz\\n' '{digest}' | sha256sum -c -; \
                 mkdir package; tar -xzf server.tar.gz -C package --strip-components=1; \
                 cd package; sudo ./INSTALL --deploy-authorized-key ../deploy.pub {}",
                install_args.join(" ")
            );
            self.admin_command(profile, admin, &command, true)
        })();

        let cleanup = self.admin_command(profile, admin, &format!("rm -rf {remote_tmp}"), false);
        if let Err(error) = &cleanup {
            eprintln!("warning: remote bootstrap cleanup failed for {remote_tmp}: {error}");
        }
        result?;
        if has_tunnel { cleanup?; }
        Ok(())
    }

    fn admin_mkdir(&self, profile: &HostProfile, admin: &AdminAccess, path: &str) -> Result<()> {
        self.admin_command(profile, admin, &format!("mkdir -m 700 {path}"), false)
    }

    fn admin_output(
        &self,
        profile: &HostProfile,
        admin: &AdminAccess,
        remote: &str,
    ) -> Result<crate::util::command::CommandOutput> {
        let mut spec = CommandSpec::new("ssh");
        if let Some(port) = admin.port_override(profile) {
            spec = spec.arg("-p").arg(port.to_string());
        }
        spec = admin.with_identity(spec);
        spec = spec.arg(admin.target(profile)?).arg(remote);
        self.runner.run(&spec)
    }

    fn admin_command(
        &self,
        profile: &HostProfile,
        admin: &AdminAccess,
        remote: &str,
        tty: bool,
    ) -> Result<()> {
        let mut spec = CommandSpec::new("ssh");
        if tty {
            spec = spec.arg("-tt");
        }
        if let Some(port) = admin.port_override(profile) {
            spec = spec.arg("-p").arg(port.to_string());
        }
        spec = admin.with_identity(spec);
        spec = spec.arg(admin.target(profile)?).arg(remote);
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }

    fn admin_scp(
        &self,
        profile: &HostProfile,
        admin: &AdminAccess,
        source: &Path,
        remote_path: &str,
    ) -> Result<()> {
        let mut spec = CommandSpec::new("scp");
        if let Some(port) = admin.port_override(profile) {
            spec = spec.arg("-P").arg(port.to_string());
        }
        spec = admin.with_identity(spec);
        let target = format!("{}:{remote_path}", admin.target(profile)?);
        spec = spec.arg(source.as_os_str()).arg(target);
        self.runner.run_passthrough(&spec)?.ensure_success(&spec)?;
        Ok(())
    }
}

pub(super) fn reject_ssh_transport_failure(output: &crate::util::command::CommandOutput) -> Result<()> {
    if output.code == Some(255) {
        let stderr = output.stderr_string();
        let message = if stderr.contains("Permission denied") {
            "Authentication failed".to_owned()
        } else {
            format!("administrator SSH connection failed: {stderr}")
        };
        return Err(RipuhError::Message(message));
    }
    Ok(())
}

fn resolve_identity(
    profile: &HostProfile,
    explicit: Option<&DeployIdentityName>,
) -> Result<DeployIdentityName> {
    match explicit {
        Some(identity) => Ok(identity.clone()),
        None => profile.default_identity(),
    }
}

fn validate_ssh_alias(alias: &str) -> Result<()> {
    let bytes = alias.as_bytes();
    let valid = (1..=255).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(RipuhError::Validation(
            "invalid --admin-ssh-host".to_owned(),
        ))
    }
}

fn collect_server_packages(root: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    if depth > 5 {
        return;
    }
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_server_packages(&path, depth + 1, out);
            continue;
        }
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if name.starts_with("ripuh_") && name.ends_with(".tar.gz") {
            out.push(path);
        }
    }
}

pub(super) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).map_err(|err| io_error(path, err))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 1024 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|err| io_error(path, err))?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
