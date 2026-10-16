# Application management implementation

## Purpose

Own application identity, validation, registry persistence, generated systemd units, and high-level service management.

### `config.rs`
Validated `AppName`, deterministic service-user identity, raw/validated TOML models, path policy, retention policy, and loopback health configuration validation.

### `registry.rs`
Persists validated application definitions under `/etc/ripuh/apps` and rejects root overlap between registered applications.

### `unit.rs`
Renders RIPUH-owned systemd units and refuses to overwrite/remove a pre-existing unit unless its contents match the unit RIPUH derives for the application.

### `manager.rs`
Read-oriented application status plus lifecycle/log orchestration through injected `ServiceManager` behavior.
