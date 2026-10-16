use super::{EdgeRoute, TlsMode};
use crate::config::RipuhPaths;

pub fn certificate_exists(paths: &RipuhPaths, route: &EdgeRoute) -> bool {
    certificate_paths(paths, route).0.is_file() && certificate_paths(paths, route).1.is_file()
}

pub fn certificate_paths(paths: &RipuhPaths, route: &EdgeRoute) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = paths.certbot_root.join("live").join(route.host.as_str());
    (base.join("fullchain.pem"), base.join("privkey.pem"))
}

pub fn render(paths: &RipuhPaths, routes: &[EdgeRoute]) -> String {
    let mut out = String::from("# Managed by RIPUH. Manual edits will be replaced.\n\nmap $http_upgrade $ripuh_connection_upgrade {\n    default upgrade;\n    '' close;\n}\n\n");
    for route in routes {
        let has_cert = route.tls == TlsMode::Auto && certificate_exists(paths, route);
        out.push_str(&render_http(paths, route, has_cert));
        if has_cert { out.push_str(&render_https(paths, route)); }
    }
    out
}

fn render_http(paths: &RipuhPaths, route: &EdgeRoute, redirect: bool) -> String {
    let action = if redirect {
        "        return 301 https://$host$request_uri;\n".to_owned()
    } else {
        proxy_block(route)
    };
    format!(
        "server {{\n    listen 80;\n    listen [::]:80;\n    server_name {host};\n\n    location ^~ /.well-known/acme-challenge/ {{\n        root {webroot};\n        default_type text/plain;\n        try_files $uri =404;\n    }}\n\n    location / {{\n{action}    }}\n}}\n\n",
        host = route.host,
        webroot = paths.acme_webroot.display(),
    )
}

fn render_https(paths: &RipuhPaths, route: &EdgeRoute) -> String {
    let (fullchain, private) = certificate_paths(paths, route);
    format!(
        "server {{\n    listen 443 ssl;\n    listen [::]:443 ssl;\n    server_name {host};\n\n    ssl_certificate {fullchain};\n    ssl_certificate_key {private};\n\n    location / {{\n{proxy}    }}\n}}\n\n",
        host = route.host,
        fullchain = fullchain.display(),
        private = private.display(),
        proxy = proxy_block(route),
    )
}

fn proxy_block(route: &EdgeRoute) -> String {
    format!(
        "        # RIPUH app: {app}\n        proxy_pass {upstream};\n        proxy_http_version 1.1;\n        proxy_set_header Host $host;\n        proxy_set_header X-Real-IP $remote_addr;\n        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n        proxy_set_header X-Forwarded-Proto $scheme;\n        proxy_set_header Upgrade $http_upgrade;\n        proxy_set_header Connection $ripuh_connection_upgrade;\n        proxy_buffering off;\n",
        app = route.app,
        upstream = route.upstream,
    )
}
