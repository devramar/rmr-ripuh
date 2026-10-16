# Platform integration implementation

## Purpose

Centralize the host-varying operations that currently target Ubuntu/systemd.

### `service_manager.rs`
`ServiceManager` plus the systemd/journald implementation. Structured command arguments are used; no shell interpolation is involved.

### `package_manager.rs`
`PackageManager` and the non-interactive apt implementation used by host bootstrap.

### `user_manager.rs`
`UserManager` and Ubuntu system-user creation with strict host-username validation.

### `src/util/command.rs`
The lower-level `CommandSpec`/`CommandRunner` seam shared by platform adapters and trusted external integrations. Tests use a recording runner instead of mutating the host.
