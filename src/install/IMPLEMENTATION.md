# Installer implementation

## Purpose

Install or repair Ubuntu prerequisites and RIPUH-managed host policy.

### `mod.rs`
Ubuntu validation, apt workflow, binary self-install, deploy/updater users, filesystem layout, named deployment-key import/migration, validated SSH/sudoers policy, updater units, optional edge-module delegation, and final doctor pass. Also exposes module-only install entrypoints for Nginx and auto-TLS.

### `system_files.rs`
Generates narrow sudo policy. `updater` may process ingress and start/stop/restart registered apps through semantic `ripuh-priv` commands; it does not receive arbitrary sudo.

### `scripts/package_release.py`
Builds separate VM/server and workstation-client distribution trees rather than coupling `ripuhdev` to the host package.
