# Distribution Lifecycle implementation

## Purpose

Provide explicit safe-replacement and destructive-removal semantics for the VM-side product.

### `mod.rs`
Validates root authority, disables/removes updater control-plane files, SSH/sudo policy and binaries, and optionally purges app units/users plus RIPUH-owned data. Purge also removes RIPUH's Nginx config and Certbot renewal integration while retaining external apt packages.

### `scripts/package_release.py`
Builds independent versioned/latest server and workstation product surfaces. Latest outputs are copies rather than filesystem symlinks.

### `scripts/install`, `scripts/update`, `scripts/uninstall`
User-local `ripuhdev` lifecycle. Scripts work beside a packaged binary or from a source checkout; `--purge` is the only local path that deletes workstation profiles/private deployment identities.
