# RIPUH implementation map

## Purpose

The package builds three binaries from one shared library:

- `ripuh` — VM/operator CLI and unprivileged orchestration entrypoint;
- `ripuh-priv` — constrained privileged semantic operations;
- `ripuhdev` — workstation host/profile/trust/bootstrap/upload client.

## Design

Implementation is split by domain responsibility rather than CLI command. Platform-dependent actions remain behind small traits or the central `CommandRunner`; filesystem/domain logic remains directly testable in isolated roots.

### `src/dev/`
Workstation host profiles, user-only deployment identities, one-time admin bootstrap/authorisation, restricted connection tests, artifact uploads, optional module selection, and nested server-package discovery beneath the split distribution tree.

### `src/deploy_keys/`
Named server-side deployment public-key registry and generated OpenSSH authorized-key state.

### `src/cli/`
VM/operator intent. Includes base/module installation, uninstall, app management, hooks, updater, deploy-key and edge commands while keeping algorithms in domain modules.

### `src/privilege/`
Semantic sudo boundary. Edge mutation joins apps/deployments/hooks/updater/deploy-key operations without accepting arbitrary service names, filesystem targets, or shell fragments.

### `src/app/`
Validated application identity/configuration, registry, generated systemd units, dedicated service users, and application-level management.

### `src/deployment/`
Artifact validation, staging, immutable releases, atomic activation, history, health, rollback, and retention.

### `src/hooks/`
Trusted host-side lifecycle extensions.

### `src/updater/`
Ready-marker discovery, quarantine, serialized automatic deployment, restricted SFTP policy, and updater status.

### `src/install/`
Ubuntu bootstrap and idempotent host repair. Installs the core control plane and delegates optional Nginx/auto-TLS module setup to `src/edge/`.

### `src/edge/`
Validated edge-route domain, route registry, generated Nginx configuration, transactional config application, optional module installation, Certbot HTTP-01 issuance, and renewal integration.

### `src/uninstall/`
Replacement-safe core removal and explicit destructive purge. External apt packages are not blindly removed.

### `src/platform/`
Small seams over package, user, and service management. External command execution is centralized through `CommandRunner` rather than shell interpolation.

### `scripts/package_release.py`
Builds separate `dist/ripuh/` and `dist/ripuhdev/` version/latest trees.

### `scripts/install`, `scripts/update`, `scripts/uninstall`
User-local `ripuhdev` lifecycle from either a source checkout or packaged workstation distribution.
