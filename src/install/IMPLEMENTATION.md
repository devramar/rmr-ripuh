# Installer implementation

## Purpose

Install or repair the Ubuntu host prerequisites and RIPUH-managed host policy.

### `mod.rs`
Ubuntu validation, apt workflow, binary self-install, deploy/updater users, filesystem layout, authorized keys, validated SSH/sudoers policy, updater units, and final doctor pass.

### `system_files.rs`
Generates the narrow sudo policy. `updater` may process ingress and start/stop/restart registered apps through semantic `ripuh-priv` commands; it does not receive arbitrary sudo.

### `scripts/package_release.py`
Developer-side packaging helper that creates a release tarball containing adjacent `ripuh`, `ripuh-priv`, `INSTALL`, and manifest/checksum files.
