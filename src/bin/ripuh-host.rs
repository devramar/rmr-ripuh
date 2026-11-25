//! SCM entrypoint for Windows application services; the broker arrives in W3.
#[cfg(windows)]
fn main() {
    if let Err(error) = ripuh::platform::windows::host::run() {
        eprintln!("ripuh-host: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("ripuh-host is a Windows-only service entrypoint");
    std::process::exit(1);
}
