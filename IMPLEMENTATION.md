# RIPUH implementation map

This is a newcomer index, not a second copy of the Rust source. Start here to find the owning module, then read the code. Use subsystem `ARCHITECTURE.md` only when you need the cross-file trust/lifecycle model.

## Products

- `src/main.rs` + `src/cli/` — **`ripuh`**, the VM/operator CLI.
- `src/bin/ripuh-priv.rs` + `src/privilege/` — **`ripuh-priv`**, the constrained root helper.
- `src/bin/ripuh-host.rs` + `src/app/runtime.rs` — shared release resolution and native launch (Unix `exec`, Windows SCM/Job Objects); Windows also hosts the broker.
- `src/bin/ripuhdev.rs` + `src/dev/` — **`ripuhdev`**, workstation profiles, trust bootstrap and uploads.

## Server domains

- `src/app/` — validated app identity/config, registry, generated systemd units and service management.
- `src/deployment/` — artifact inspection/extraction, staging, immutable releases, atomic activation, health, rollback, history and retention.
- `src/hooks/` — trusted copied lifecycle scripts and gate/observer dispatch.
- `src/updater/` — restricted upload ingress, `.ready` processing, quarantine and systemd path activation.
- `src/deploy_keys/` — named deployment public keys and generated restricted OpenSSH authorization state.
- `src/install/` — platform-dispatched host bootstrap: full Ubuntu setup plus the Windows W1 foundation.
- `src/edge/` — optional Linux Nginx routing and Certbot HTTP-01 integration; Windows Caddy arrives in W8.
- `src/uninstall/` — replacement-safe control-plane removal and explicit purge.
- `src/doctor.rs` — read-only host consistency diagnostics.

## Host integration

- `src/platform/` — explicit host-platform identity plus small service/package/user seams. Linux is complete; Windows is filled in milestone-by-milestone rather than hidden behind fake universal APIs.
- `src/util/command.rs` — the shared structured `CommandSpec` / `CommandRunner` boundary. External commands are arguments, not shell strings.
- `src/config.rs` — fixed Linux/Windows production filesystem layouts plus explicit isolated platform roots for tests.

## Distribution and release gates

- `scripts/build` — platform-aware source build wrapper; Windows cross-builds use `cargo-xwin`.
- `scripts/check` — short-circuiting developer gate across native quality/tests and the Windows MSVC target.
- `scripts/package_release.py` — independent `dist/ripuh` and `dist/ripuhdev` products.
- `scripts/install`, `update`, `uninstall` — user-local `ripuhdev` lifecycle.
- `scripts/release_check.py` — 1.0 source/build/package release gate.
- `scripts/acceptance_ubuntu.sh` — destructive disposable-Ubuntu install/deploy/rollback/replace/purge scenario.
- `docs/releasing.md` — maintainer release procedure and evidence expectations.
