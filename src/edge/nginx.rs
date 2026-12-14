//! Nginx configuration renderer for validated RIPUH edge routes.
//!
//! This module is intentionally pure: it renders desired configuration but never invokes
//! Nginx. Transactional file installation/testing/reload belongs to the Nginx provider.

use super::{EdgeRoute, TlsMode};
use crate::config::RipuhPaths;
use std::path::PathBuf;

pub fn certificate_exists(paths: &RipuhPaths, route: &EdgeRoute) -> bool {
    let (fullchain, private_key) = certificate_paths(paths, route);
    fullchain.is_file() && private_key.is_file()
}

pub fn certificate_paths(paths: &RipuhPaths, route: &EdgeRoute) -> (PathBuf, PathBuf) {
    let base = paths.certbot_root.join("live").join(route.host.as_str());
    (base.join("fullchain.pem"), base.join("privkey.pem"))
}

pub fn render(paths: &RipuhPaths, routes: &[EdgeRoute]) -> String {
    let mut output = String::from(
        "# Managed by RIPUH. Manual edits will be replaced.\n\n\
         map $http_upgrade $ripuh_connection_upgrade {\n\
         \x20   default upgrade;\n\
         \x20   '' close;\n\
         }\n\n",
    );

    for route in routes {
        let has_certificate = route.tls == TlsMode::Auto && certificate_exists(paths, route);
        output.push_str(&render_http(paths, route, has_certificate));
        if has_certificate {
            output.push_str(&render_https(paths, route));
        }
    }
    output
}

fn render_http(paths: &RipuhPaths, route: &EdgeRoute, redirect: bool) -> String {
    let action = if redirect {
        "        return 301 https://$host$request_uri;\n".to_owned()
    } else {
        proxy_block(route)
    };

    format!(
        "server {{\n\
         \x20   listen 80;\n\
         \x20   listen [::]:80;\n\
         \x20   server_name {host};\n\n\
         \x20   location ^~ /.well-known/acme-challenge/ {{\n\
         \x20       root {webroot};\n\
         \x20       default_type text/plain;\n\
         \x20       try_files $uri =404;\n\
         \x20   }}\n\n\
         \x20   location / {{\n\
         {action}\
         \x20   }}\n\
         }}\n\n",
        host = route.host,
        webroot = paths.acme_webroot.display(),
    )
}

fn render_https(paths: &RipuhPaths, route: &EdgeRoute) -> String {
    let (fullchain, private_key) = certificate_paths(paths, route);
    format!(
        "server {{\n\
         \x20   listen 443 ssl;\n\
         \x20   listen [::]:443 ssl;\n\
         \x20   server_name {host};\n\n\
         \x20   ssl_certificate {fullchain};\n\
         \x20   ssl_certificate_key {private_key};\n\n\
         \x20   location / {{\n\
         {proxy}\
         \x20   }}\n\
         }}\n\n",
        host = route.host,
        fullchain = fullchain.display(),
        private_key = private_key.display(),
        proxy = proxy_block(route),
    )
}

fn proxy_block(route: &EdgeRoute) -> String {
    format!(
        "        # RIPUH app: {app}\n\
         \x20       proxy_pass {upstream};\n\
         \x20       proxy_http_version 1.1;\n\
         \x20       proxy_set_header Host $host;\n\
         \x20       proxy_set_header X-Real-IP $remote_addr;\n\
         \x20       proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n\
         \x20       proxy_set_header X-Forwarded-Proto $scheme;\n\
         \x20       proxy_set_header Upgrade $http_upgrade;\n\
         \x20       proxy_set_header Connection $ripuh_connection_upgrade;\n\
         \x20       proxy_buffering off;\n",
        app = route.app,
        upstream = route.upstream,
    )
}
