//! Native application launcher; Windows additionally hosts the SCM broker.
#[cfg(windows)]
fn main() {
    if let Err(error) = ripuh::platform::windows::host::run() {
        eprintln!("ripuh-host: {error}");
        std::process::exit(1);
    }
}

#[cfg(unix)]
fn main() {
    if let Err(error) = run_unix() {
        eprintln!("ripuh-host: {error}");
        std::process::exit(1);
    }
}

#[cfg(unix)]
fn run_unix() -> ripuh::Result<()> {
    use ripuh::RipuhError;
    use ripuh::app::{AppName, AppRegistry, runtime};
    use ripuh::config::RipuhPaths;
    use std::os::unix::process::CommandExt;

    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3
        || !matches!(
            args[1].as_str(),
            "app" | "app-tracked" | "run-begin" | "run-end"
        )
    {
        return Err(RipuhError::Message(
            "usage: ripuh-host app <name> (other modes are internal systemd callbacks)".into(),
        ));
    }
    let app = AppRegistry::new(RipuhPaths::production()).load(&AppName::parse(&args[2])?)?;
    use ripuh::deployment::execution;
    let invocation = std::env::var("INVOCATION_ID").unwrap_or_default();
    let target = match args[1].as_str() {
        "run-begin" | "run-end" => {
            // These callbacks never execute application code as root.
            if unsafe { libc::geteuid() } != 0 {
                return Err(RipuhError::Privilege(
                    "execution callback requires root".into(),
                ));
            }
            if args[1] == "run-begin" {
                return execution::begin(&app, &invocation);
            }
            return execution::finish(
                &app,
                &invocation,
                &std::env::var("SERVICE_RESULT").unwrap_or_default(),
                &std::env::var("EXIT_CODE").unwrap_or_default(),
                &std::env::var("EXIT_STATUS").unwrap_or_default(),
            );
        }
        "app-tracked" => {
            let release = execution::bound_release(&app, &invocation)?.ok_or_else(|| {
                RipuhError::Message("no trusted binding for this service invocation".into())
            })?;
            runtime::resolve_release(&app, &release)?
        }
        _ => runtime::resolve(&app)?,
    };
    // The unit already runs as the dedicated account. exec preserves PID, signals,
    // environment and credentials; no extra supervisor or shell is introduced.
    Err(std::process::Command::new(&target.executable)
        .current_dir(&target.directory)
        .exec()
        .into())
}

#[cfg(not(any(unix, windows)))]
fn main() {
    eprintln!("ripuh-host: unsupported host platform");
    std::process::exit(1);
}
