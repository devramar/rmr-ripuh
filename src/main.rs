//! Native operator entrypoint; dispatch and privilege policy live in the shared CLI.

fn main() {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_max_level(tracing::Level::WARN)
        .init();

    if let Err(error) = ripuh::cli::run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
