# RIPUH implementation map

## Purpose

The package builds three binaries from one shared library:

- `ripuh` — VM/operator CLI and unprivileged orchestration entrypoint;
- `ripuh-priv` — constrained privileged semantic operations;
- `ripuhdev` — workstation host/profile/trust/bootstrap/upload client.

## Design

The implementation is split by domain responsibility rather than by command-line command. Platform-dependent actions remain behind small traits or the central `CommandRunner`; filesystem/domain logic remains directly testable in temporary roots.

### `src/dev/`
Workstation host profiles, user-only deployment identities, one-time admin bootstrap/authorisation, restricted connection tests, and artifact uploads.

### `src/deploy_keys/`
Named server-side deployment public-key registry and generated OpenSSH authorized-key state.

### `src/cli/`
Parses VM/operator intent and delegates to domain services. It does not contain deployment algorithms.

### `src/privilege/`
Defines the sudo boundary. Callers pass application/deployment identities and semantic actions rather than arbitrary service names, paths, or shell fragments.

### `src/app/`
Validated application identity/configuration, registry, generated systemd units, and application-level management.

### `src/deployment/`
Artifact validation, staging, immutable releases, atomic activation, history, health, and rollback.

### `src/hooks/`
Trusted host-side lifecycle extensions.

### `src/updater/`
Ready-marker discovery, quarantine, serialized automatic deployment, restricted SFTP policy, and updater status.

### `src/install/`
Ubuntu bootstrap and idempotent host repair/upgrade workflow. Existing flat deployment-key configuration is migrated into the named registry.

### `src/platform/`
Small seams over package, user, and service management. External command execution is centralized through `CommandRunner` rather than shell interpolation.
