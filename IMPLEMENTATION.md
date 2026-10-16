# RIPUH implementation map

This is a newcomer index, not a second copy of the Rust source. Start here to find the owning module, then read the code. Use subsystem `ARCHITECTURE.md` only when you need the cross-file trust/lifecycle model.

## Products

- `src/main.rs` + `src/cli/` — **`ripuh`**, the VM/operator CLI.
- `src/bin/ripuh-priv.rs` + `src/privilege/` — **`ripuh-priv`**, the constrained root helper.
- `src/bin/ripuhdev.rs` + `src/dev/` — **`ripuhdev`**, workstation profiles, trust bootstrap and uploads.

## Server domains

- `src/app/` — validated app identity/config, registry, generated systemd units and service management.
- `src/deployment/` — artifact inspection/extraction, staging, immutable releases, atomic activation, health, rollback, history and retention.
- `src/hooks/` — trusted copied lifecycle scripts and gate/observer dispatch.
- `src/updater/` — restricted upload ingress, `.ready` processing, quarantine and systemd path activation.
- `src/deploy_keys/` — named deployment public keys and generated restricted OpenSSH authorization state.
- `src/install/` — idempotent Ubuntu host/bootstrap repair.
- `src/edge/` — optional Nginx routing and Certbot HTTP-01 integration.
- `src/uninstall/` — replacement-safe control-plane removal and explicit purge.
- `src/doctor.rs` — read-only host consistency diagnostics.

## Host integration

- `src/platform/` — small `ServiceManager`, `PackageManager` and `UserManager` seams over the current Linux implementation.
- `src/util/command.rs` — the shared structured `CommandSpec` / `CommandRunner` boundary. External commands are arguments, not shell strings.
- `src/config.rs` — fixed production filesystem layout plus isolated test roots.

## Distribution and release gates

- `scripts/package_release.py` — independent `dist/ripuh` and `dist/ripuhdev` products.
- `scripts/install`, `update`, `uninstall` — user-local `ripuhdev` lifecycle.
- `scripts/release_check.py` — 1.0 source/build/package release gate.
- `scripts/acceptance_ubuntu.sh` — destructive disposable-Ubuntu install/deploy/rollback/replace/purge scenario.
- `docs/releasing.md` — maintainer release procedure and evidence expectations.
