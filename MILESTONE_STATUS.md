# Milestone status

This snapshot targets RIPUH **Milestone 0 + Milestone 1** together.

## Implemented

### Milestone 0

- single Rust package with shared `ripuh` library;
- `ripuh` and `ripuh-priv` binaries;
- typed error/config/path foundations;
- `CommandSpec`, `CommandRunner`, `ProcessCommandRunner`, and deterministic recording fake;
- `PackageManager`, `UserManager`, and `ServiceManager` seams;
- `ripuh version`;
- read-only `ripuh doctor`;
- isolated filesystem constructors for tests without privileged path overrides.

### Milestone 1

- validated `AppName`, derived service identity, raw/validated app config;
- application registry under `/etc/ripuh/apps`;
- install-root overlap checks and path/input validation;
- generated systemd units with basic hardening;
- semantic privileged helper operations only;
- systemd status/start/stop/restart/enable/disable integration;
- journald log access;
- `ripuh list`;
- `ripuh add <app>` from flags or TOML;
- `ripuh remove <app>`;
- `ripuh <app> config|validate|status|start|stop|restart|logs`;
- fake-backed orchestration tests covering registry, units, systemd commands, privilege routing, and app installation.

## Deliberately not implemented yet

- artifact archive ingestion;
- immutable release directories and `current` symlink management;
- executable/release deployment;
- health-check execution and automatic rollback;
- hooks;
- SCP/SFTP ingress and ready markers;
- `systemd.path` updater;
- clean-host `INSTALL` bootstrap;
- Nginx/Certbot edge management.

Those are later roadmap milestones.

## Validation note for this snapshot

The build environment used to generate this ZIP does **not** contain `rustc` or `cargo`, and outbound package installation is unavailable. The source therefore received structural/static review and fake-backed test authoring, but `cargo build` and `cargo test` could not be executed here.

The first action on a Rust-enabled machine should be:

```bash
cargo build --all-targets
cargo test --all-targets
```

A `Cargo.lock` is intentionally not fabricated; generate it with the first successful Cargo build and commit it for the application repository.
