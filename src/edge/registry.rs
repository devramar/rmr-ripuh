//! Root-owned desired-state registry for edge routes.

use super::{EdgeHost, EdgeRoute, RawEdgeRoute};
use crate::config::RipuhPaths;
use crate::error::{Result, RipuhError, io_error};
use crate::util::atomic_file::write_atomic;
use std::fs;

#[derive(Clone)]
pub struct EdgeRouteRegistry {
    paths: RipuhPaths,
}

impl EdgeRouteRegistry {
    pub fn new(paths: RipuhPaths) -> Self {
        Self { paths }
    }

    pub fn save(&self, route: &EdgeRoute) -> Result<()> {
        fs::create_dir_all(&self.paths.edge_routes_dir)
            .map_err(|error| io_error(&self.paths.edge_routes_dir, error))?;
        write_atomic(
            &self.path(&route.host),
            toml::to_string_pretty(&route.to_raw())?.as_bytes(),
            0o644,
        )
    }

    pub fn load(&self, host: &EdgeHost) -> Result<EdgeRoute> {
        let path = self.path(host);
        let text = fs::read_to_string(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                RipuhError::Message(format!("edge route '{host}' does not exist"))
            } else {
                io_error(&path, error)
            }
        })?;
        let route = EdgeRoute::validate(toml::from_str::<RawEdgeRoute>(&text)?)?;
        if &route.host != host {
            return Err(RipuhError::Validation(format!(
                "edge route filename/host mismatch for '{host}'"
            )));
        }
        Ok(route)
    }

    pub fn list(&self) -> Result<Vec<EdgeRoute>> {
        let entries = match fs::read_dir(&self.paths.edge_routes_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error(&self.paths.edge_routes_dir, error)),
        };

        let mut routes = Vec::new();
        for entry in entries {
            let path = entry
                .map_err(|error| io_error(&self.paths.edge_routes_dir, error))?
                .path();
            if path.extension().and_then(|value| value.to_str()) != Some("toml") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|value| value.to_str())
                .ok_or_else(|| {
                    RipuhError::Validation(format!(
                        "invalid edge route filename: {}",
                        path.display()
                    ))
                })?;
            routes.push(self.load(&EdgeHost::parse(stem.to_owned())?)?);
        }
        routes.sort_by(|left, right| left.host.cmp(&right.host));
        Ok(routes)
    }

    pub fn remove(&self, host: &EdgeHost) -> Result<()> {
        let path = self.path(host);
        fs::remove_file(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                RipuhError::Message(format!("edge route '{host}' does not exist"))
            } else {
                io_error(&path, error)
            }
        })
    }

    pub fn exists(&self, host: &EdgeHost) -> bool {
        self.path(host).is_file()
    }

    fn path(&self, host: &EdgeHost) -> std::path::PathBuf {
        self.paths
            .edge_routes_dir
            .join(format!("{}.toml", host.as_str()))
    }
}
