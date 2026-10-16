# Developer workstation implementation

## Purpose

Provide `ripuhdev` without coupling workstation state to privileged server configuration.

### `model.rs`
Validated host-profile names and serializable host profiles. Profiles contain only deployment connection information/default identity; admin SSH credentials are never serialized.

### `paths.rs`
Current-user configuration resolution and private local directory/key modes on Unix. Production uses `$XDG_CONFIG_HOME/ripuh` or `~/.config/ripuh` on Unix and prepares `%APPDATA%/ripuh` path behavior for future Windows work.

### `registry.rs`
Atomic host-profile reads/writes below `hosts/`.

### `manager.rs`
Ed25519 deployment-key generation, remote bootstrap, public-key authorisation/revocation, restricted-SFTP testing, recursive server-package discovery under split `dist/`, artifact/checksum/ready uploads, and validated optional remote-module selection.

### `src/bin/ripuhdev.rs`
Human CLI for init, host/profile management, identity management, authorisation, testing and upload. Interactive init prompts for Nginx/auto-TLS and ACME email when options are not fixed by flags.

### `scripts/install`, `scripts/update`, `scripts/uninstall`
User-local client lifecycle from source or a packaged workstation distribution.
