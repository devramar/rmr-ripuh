//! Typed remote administration. Separate interactive SSH access lives in manager.

use crate::app::AppName;
use crate::deployment::ReleaseId;
use crate::edge::{EdgeHost, EdgeRoute, validate_email};
use crate::error::{Result, RipuhError};
use crate::platform::HostPlatform;
use crate::util::command::CommandOutput;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationRequest {
    Status,
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
    Logs { follow: bool, lines: Option<u32>, since: Option<String> },
    Config,
    Validate,
    VersionList,
    VersionCurrent,
    VersionSet { release: ReleaseId, restart_now: bool },
}

/// Host-level edge operations travel through administrator SSH, never deploy SFTP.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EdgeRequest {
    Status,
    RouteList,
    RouteShow { host: EdgeHost },
    RoutePut { route: EdgeRoute, replace: bool },
    RouteRemove { host: EdgeHost },
    Test,
    Reload,
    TlsIssue { host: EdgeHost },
    TlsRenew { dry_run: bool },
    InstallNginx { tls_email: Option<String> },
    Uninstall { provider: Option<crate::edge::EdgeProviderKind> },
}

impl EdgeRequest {
    fn needs_elevation(&self) -> bool {
        !matches!(self, Self::Status | Self::RouteList | Self::RouteShow { .. })
    }

    fn validate(&self) -> Result<()> {
        match self {
            Self::RoutePut { route, .. } => { EdgeRoute::validate(route.to_raw())?; }
            Self::InstallNginx { tls_email: Some(email) } => validate_email(email)?,
            _ => {}
        }
        Ok(())
    }

    fn arguments(&self) -> Vec<String> {
        let mut args = vec!["edge".to_owned()];
        let tail: Vec<String> = match self {
            Self::Status => vec!["status".into()],
            Self::RouteList => vec!["route".into(), "list".into()],
            Self::RouteShow { host } => vec!["route".into(), "show".into(), host.to_string()],
            Self::RoutePut { route, replace } => vec![
                "route".into(), (if *replace { "edit" } else { "add" }).into(),
                route.host.to_string(), "--app".into(), route.app.to_string(),
                "--upstream".into(), route.upstream.clone(), "--tls".into(), route.tls.to_string(),
            ],
            Self::RouteRemove { host } => vec!["route".into(), "remove".into(), host.to_string()],
            Self::Test => vec!["test".into()],
            Self::Reload => vec!["reload".into()],
            Self::TlsIssue { host } => vec!["tls".into(), "issue".into(), host.to_string()],
            Self::TlsRenew { dry_run } => {
                let mut tail = vec!["tls".into(), "renew".into()];
                if *dry_run { tail.push("--dry-run".into()); }
                tail
            }
            Self::Uninstall { provider } => {
                let mut tail = vec!["uninstall".into()];
                if let Some(provider) = provider { tail.push(provider.to_string()); }
                tail
            }
            Self::InstallNginx { tls_email } => {
                let mut tail = vec!["install".into(), "nginx".into()];
                if let Some(email) = tls_email { tail.push(format!("--tls-email={email}")); }
                tail
            }
        };
        args.extend(tail);
        args
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdminRequest {
    Doctor,
    List,
    Edge(EdgeRequest),
    Template { app: AppName },
    Remove { app: AppName },
    Application { app: AppName, operation: ApplicationRequest },
}

impl AdminRequest {
    pub(super) fn needs_elevation(&self) -> bool {
        if let Self::Edge(request) = self { return request.needs_elevation(); }
        matches!(self, Self::Doctor | Self::Remove { .. } | Self::Application { operation: ApplicationRequest::Start | ApplicationRequest::Stop | ApplicationRequest::Restart | ApplicationRequest::Enable | ApplicationRequest::Disable | ApplicationRequest::Logs { .. } | ApplicationRequest::VersionList | ApplicationRequest::VersionCurrent | ApplicationRequest::VersionSet { .. }, .. })
    }

    pub(super) fn can_capture(&self) -> bool {
        !self.needs_elevation()
    }

    fn arguments(&self) -> Vec<String> {
        match self {
            Self::Edge(request) => request.arguments(),
            Self::Doctor => vec!["doctor".to_owned()],
            Self::List => vec!["list".to_owned()],
            Self::Template { app } => vec!["template".into(), app.to_string()],
            Self::Remove { app } => vec!["remove".into(), app.to_string()],
            Self::Application { app, operation } => {
                let mut args = vec![app.to_string()];
                args.push(match operation {
                    ApplicationRequest::Status => "status",
                    ApplicationRequest::Start => "start",
                    ApplicationRequest::Stop => "stop",
                    ApplicationRequest::Restart => "restart",
                    ApplicationRequest::Enable => "enable",
                    ApplicationRequest::Disable => "disable",
                    ApplicationRequest::Logs { .. } => "logs",
                    ApplicationRequest::Config => "config",
                    ApplicationRequest::Validate => "validate",
                    ApplicationRequest::VersionList | ApplicationRequest::VersionCurrent | ApplicationRequest::VersionSet { .. } => "version",
                }.to_owned());
                if let ApplicationRequest::Logs { follow, lines, since } = operation {
                    if *follow { args.push("--follow".to_owned()); }
                    if let Some(lines) = lines { args.extend(["--lines".to_owned(), lines.to_string()]); }
                    if let Some(since) = since { args.push(format!("--since={since}")); }
                }
                match operation {
                    ApplicationRequest::VersionList => args.push("list".into()),
                    ApplicationRequest::VersionCurrent => args.push("current".into()),
                    ApplicationRequest::VersionSet { release, restart_now } => {
                        args.extend(["set".into(), release.to_string()]);
                        if *restart_now { args.push("--restart-now".into()); }
                    }
                    _ => {}
                }
                args
            }
        }
    }

    pub(super) fn command(&self, interactive: bool) -> Result<String> {
        if let Self::Application { app, .. } | Self::Template { app } | Self::Remove { app } = self {
            validate_app_scope(app)?;
        }
        if let Self::Application { operation: ApplicationRequest::Logs { since: Some(since), .. }, .. } = self {
            if since.is_empty() || since.len() > 256 || since.chars().any(char::is_control) {
                return Err(RipuhError::Validation("--since must be a nonempty timestamp or relative time (at most 256 bytes, no control characters)".to_owned()));
            }
        }
        if let Self::Edge(request) = self { request.validate()?; }
        Ok(linux_command(&self.arguments(), self.needs_elevation(), interactive))
    }
}

/// Names interpreted by the server's root clap command are not application scopes.
pub fn validate_app_scope(app: &AppName) -> Result<()> {
    app.validate_cli_scope()
}

pub(super) fn require_linux(platform: HostPlatform) -> Result<()> {
    if platform == HostPlatform::Windows {
        return Err(RipuhError::UnsupportedPlatform("remote Windows administration awaits W6 SSH integration; use the native server CLI".to_owned()));
    }
    Ok(())
}

// SSH transmits a command string, not an argv vector. Quote every argument even
// when its current domain type is restricted. No caller-controlled executable.
pub(super) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

pub(super) fn linux_command(args: &[String], elevate: bool, interactive: bool) -> String {
    let argv = args.iter().map(|arg| quote(arg)).collect::<Vec<_>>().join(" ");
    if elevate {
        // Preflight distinguishes sudo denial from a server CLI error. The fixed
        // server binary still owns all semantic validation and privileged actions.
        let sudo = if interactive { "sudo" } else { "sudo -n" };
        format!("{sudo} -v || exit 77; exec {sudo} -- /usr/local/bin/ripuh {argv}")
    } else {
        format!("exec /usr/local/bin/ripuh {argv}")
    }
}

/// OpenSSH uses 255 for transport failures. A signal without a numeric exit
/// status is treated as interruption, not a reason to retry another platform.
pub(super) fn check_transport(output: &CommandOutput) -> Result<()> {
    if output.code == Some(255) {
        let stderr = output.stderr_string();
        let message = if stderr.contains("Permission denied")
            && (stderr.contains("publickey") || stderr.contains("password") || stderr.contains("keyboard-interactive"))
        {
            "Authentication failed"
        } else if stderr.contains("Host key verification failed") || stderr.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
            "SSH host-key verification failed"
        } else {
            "Administrator SSH connection failed"
        };
        return Err(RipuhError::RemoteAdministration { code: 255, message: message.to_owned() });
    }
    if output.code.is_none() {
        return Err(RipuhError::RemoteAdministration { code: 130, message: "Remote operation interrupted".to_owned() });
    }
    Ok(())
}

pub(super) fn check_output(output: CommandOutput) -> Result<CommandOutput> {
    check_transport(&output)?;
    match output.code {
        Some(0) => Ok(output),
        Some(77) => Err(RipuhError::RemoteAdministration { code: 77, message: "Administrator elevation failed (sudo)".to_owned() }),
        Some(code) => Err(RipuhError::RemoteAdministration { code, message: format!("Remote operation failed (exit {code})") }),
        None => unreachable!("transport check handles interrupted processes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_shell_metacharacters_as_literal_arguments() {
        assert_eq!(quote("a'b; $(touch x)"), "'a'\"'\"'b; $(touch x)'");
    }
}
