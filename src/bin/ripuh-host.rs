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
    if args.len() != 3 || args[1] != "app" {
        return Err(RipuhError::Message("usage: ripuh-host app <name>".into()));
    }
    let app = AppRegistry::new(RipuhPaths::production()).load(&AppName::parse(&args[2])?)?;
    let target = runtime::resolve(&app)?;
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
