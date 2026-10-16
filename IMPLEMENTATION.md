# RIPUH implementation map

## Purpose

The root package builds two binaries from one shared library:

- `ripuh` — operator CLI and unprivileged orchestration entrypoint;
- `ripuh-priv` — constrained privileged semantic operations.

## Design

The implementation is split by domain responsibility rather than by command-line command. Platform-dependent actions are kept behind small traits or the central `CommandRunner`; filesystem/domain logic remains directly testable in temporary roots.

### `src/cli/`
Parses operator intent and delegates to domain services. It should not contain deployment algorithms.

### `src/privilege/`
Defines the sudo boundary. Callers pass application identities and semantic actions rather than arbitrary service names, paths, or shell fragments.

### `src/app/`
Validated application identity/configuration, registry, generated systemd units, and application-level management.

### `src/deployment/`
Artifact validation, staging, immutable releases, atomic activation, history, health, and rollback.

### `src/hooks/`
Trusted host-side lifecycle extensions.

### `src/updater/`
Ready-marker discovery, quarantine, serialized automatic deployment, and updater status.

### `src/install/`
Ubuntu bootstrap and idempotent host repair/upgrade workflow.

### `src/platform/`
Small seams over package, user, and service management. External command execution is centralized through `CommandRunner` rather than shell interpolation.
