# Developer workstation implementation

## Purpose

Provide the `ripuhdev` client without coupling workstation state to privileged server configuration.

## Design

### `model.rs`
Defines validated host-profile names and serializable host profiles. Profiles contain only deployment connection information and a default identity; admin SSH credentials are never serialized.

### `paths.rs`
Resolves the current user's RIPUH configuration root and enforces private local directory/key modes on Unix. Production uses `$XDG_CONFIG_HOME/ripuh` or `~/.config/ripuh` on Unix and `%APPDATA%/ripuh` on Windows.

### `registry.rs`
Atomically reads/writes host profiles below `hosts/`.

### `manager.rs`
Owns workstation orchestration: Ed25519 deployment-key generation, remote bootstrap, public-key authorisation/revocation, restricted-SFTP testing, server-package discovery, and artifact/checksum/ready uploads. Admin connection arguments exist only in memory for the command that requested them.

### `src/bin/ripuhdev.rs`
Human CLI for `init`, host/profile management, identity management, authorisation, testing, and upload.
