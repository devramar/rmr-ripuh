# Edge Delivery implementation

## Purpose

Provide optional generated Nginx routing and Certbot-backed HTTP-01 TLS around registered loopback applications.

### `model.rs`
Validated `EdgeHost`, `TlsMode`, raw/validated route types, and loopback-only upstream normalization.

### `registry.rs`
Root-owned TOML route registry below `/etc/ripuh/edge/routes` with filename/hostname consistency checks and atomic writes.

### `nginx.rs`
Deterministic generation of RIPUH's Nginx configuration, ACME webroot locations, proxy headers/upgrades, HTTP redirects, HTTPS server blocks, and Certbot live certificate paths.

### `module_state.rs`
Optional module markers and automatic-TLS account configuration/validation.

### `install.rs`
APT-backed Nginx/Certbot module installation, generated config testing, Nginx activation, Certbot deploy hook, and RIPUH renewal systemd service/timer.

### `manager.rs`
Route/status/test/reload/TLS orchestration. Route writes are transactional and restore prior route/config state best-effort on Nginx or certificate activation failure.
