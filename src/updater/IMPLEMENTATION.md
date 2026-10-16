# Automatic ingress implementation

## Purpose

Consume completed uploaded artifacts safely and hand them to the deployment engine.

### `processor.rs`
Global updater locking, ready-marker discovery, fixed-path payload derivation, automatic deployment, cleanup, quarantine and updater status.

### `systemd.rs`
Renders the path watcher and oneshot updater service installed during bootstrap.

### `ssh.rs`
Renders the upload-only OpenSSH Match block used by the installer.
