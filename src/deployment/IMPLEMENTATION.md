# Deployment implementation

## Purpose

Own safe artifact validation, staging, immutable release storage, activation, history, runtime state, and rollback orchestration.

## Design

### `artifact.rs`
Parses artifact identity/manifest, verifies SHA-256, enforces archive resource limits, rejects traversal/links/special files, and extracts regular files/directories with normalized permissions.

### `release.rs`
Owns `releases/<id>` and the atomic `current` symlink. Release directories are immutable after installation.

### `engine.rs`
The deployment state machine. `ServiceManager`, `HealthChecker`, and `DeploymentEvents` are injected seams so filesystem logic is testable without systemd/network/hooks.

### `history.rs`
Append-only JSONL deployment phase history.

### `state.rs`
Small per-app operational summary used by status/doctor and rollback selection.

### `health.rs`
Blocking HTTP loopback health implementation. Deployment treats both unhealthy responses and request errors as deployment failures and enters rollback.
