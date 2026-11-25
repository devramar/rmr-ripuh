//! Native acceptance fixture. Deploy this as an ordinary application on either OS.
//! It uses standard user paths only and reports actual service-context filesystem access.
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn required_env(name: &str) -> io::Result<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::other(format!("missing/invalid {name}")))
}

#[cfg(windows)]
fn user_paths() -> io::Result<(PathBuf, PathBuf, PathBuf)> {
    Ok((
        required_env("USERPROFILE")?,
        required_env("APPDATA")?,
        required_env("LOCALAPPDATA")?,
    ))
}

#[cfg(not(windows))]
fn user_paths() -> io::Result<(PathBuf, PathBuf, PathBuf)> {
    let home = required_env("HOME")?;
    let config = required_env("XDG_CONFIG_HOME").unwrap_or_else(|_| home.join(".config"));
    let data = required_env("XDG_DATA_HOME").unwrap_or_else(|_| home.join(".local/share"));
    Ok((home, config, data))
}

fn can_write(directory: &Path) -> bool {
    let path = directory.join(format!(".runtime-probe-{}", uuid::Uuid::new_v4()));
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(path);
            true
        }
        Err(_) => false,
    }
}

fn main() -> io::Result<()> {
    let (home, config, data) = user_paths()?;
    let config = config.join("ripuh-runtime-probe");
    let data = data.join("ripuh-runtime-probe");
    fs::create_dir_all(&config)?;
    fs::create_dir_all(&data)?;
    let cwd = std::env::current_dir()?;
    let mut starts = OpenOptions::new()
        .create(true)
        .append(true)
        .open(data.join("starts.txt"))?;
    writeln!(starts, "{}", cwd.display())?;
    starts.sync_all()?;
    let other_home = std::env::var_os("RUNTIME_PROBE_OTHER_HOME").map(PathBuf::from);
    let report = json!({
        "cwd": cwd,
        "executable": std::env::current_exe()?,
        "username": std::env::var_os("USERNAME").or_else(|| std::env::var_os("USER")).map(|v| v.to_string_lossy().into_owned()),
        "home": home,
        "config": config,
        "data": data,
        "home_writable": can_write(&home),
        "config_writable": can_write(&config),
        "data_writable": can_write(&data),
        "release_writable": can_write(&cwd),
        "install_root_writable": cwd.parent().and_then(Path::parent).map(can_write),
        "other_home_writable": other_home.as_deref().map(can_write),
        "ripuh_data_dir_present": std::env::var_os("RIPUH_DATA_DIR").is_some(),
    });
    fs::write(
        config.join("report.json"),
        serde_json::to_vec_pretty(&report).map_err(io::Error::other)?,
    )?;
    println!("{report}");
    loop {
        std::thread::park();
    }
}
