# RIPUH

**Ramar IP Update Handler** — a small-host application deployment supervisor for Linux VMs.

This branch implements the RIPUH roadmap through **Milestone 6 / version 0.6.0**. It can bootstrap a clean Ubuntu host, register systemd applications, receive restricted SFTP uploads, validate and install immutable releases, health-check activation, automatically roll back failures, and execute trusted lifecycle hooks.

Nginx edge routing and Certbot/TLS are intentionally the next milestones (`0.7` and `0.8`).

## Architecture

RIPUH orchestrates standard host components instead of replacing them:

```text
operator / CI
     │
     ├── ripuh CLI
     │      └── sudo → ripuh-priv (semantic privileged operations)
     │
     └── deploy SFTP account
              │
              ▼
       /srv/ripuh/incoming
              │
              ▼
       systemd.path + updater
              │
              ▼
      validate / stage / activate
              │
       ┌──────┴──────┐
       ▼             ▼
    systemd       journald
       │
       ▼
 application release
```

Long-running process supervision remains owned by systemd. Logs remain owned by journald. OpenSSH owns transport. RIPUH owns registration, release state, deployment safety, hooks, and host bootstrap.

See [`ARCHITECTURE.md`](ARCHITECTURE.md), [`IMPLEMENTATION.md`](IMPLEMENTATION.md), and [`docs/quickstart.md`](docs/quickstart.md).

## Implemented through 0.6

- one Rust package with shared library plus `ripuh` and `ripuh-priv` binaries;
- injected `CommandRunner`, `PackageManager`, `UserManager`, and `ServiceManager` boundaries;
- validated application registry and generated systemd services;
- systemd lifecycle/status and journald logs;
- `.tar.gz` application artifacts with manifest + SHA-256 verification;
- adversarial archive validation and bounded extraction;
- root-controlled staging and immutable release directories;
- atomic `current` symlink activation;
- release retention and transactional manual rollback;
- HTTP loopback health checks with retry/timeout policy;
- automatic rollback and rollback health verification;
- degraded-state reporting when recovery is impossible;
- trusted copied hooks with ordering, timeouts, gate/observer behavior, execution history, and recursion suppression;
- restricted `deploy` SFTP account and ready-marker upload protocol;
- `systemd.path`/oneshot automatic updater;
- no-follow consumption of deploy-owned ingress files and quarantine for malformed/rejected uploads;
- idempotent Ubuntu installer with users, filesystem layout, SSH policy, sudoers, updater units, package setup, and doctor gate;
- native Linux RIPUH release packaging and generic artifact upload helper.

## Build and test

```bash
cargo build --all-targets
cargo test --all-targets
```

For a host distribution:

```bash
python3 scripts/package_release.py
```

RIPUH 0.6 host packages must currently be built natively on Linux. If broad Ubuntu-version compatibility matters, build release binaries on the oldest Ubuntu/glibc baseline you intend to support; static/cross-target release engineering is a later hardening concern.

## Clean-host install

Extract a packaged distribution on Ubuntu and run:

```bash
./INSTALL --deploy-authorized-key /path/to/ripuh-deploy.pub
```

Or skip the full OS upgrade when host patching is managed separately:

```bash
./INSTALL --skip-system-upgrade --deploy-authorized-key /path/to/ripuh-deploy.pub
```

`INSTALL` is intentionally thin and delegates to `ripuh install`. It never automatically reboots.

## Core CLI

```bash
ripuh version
ripuh doctor
ripuh list

ripuh add sportsfix-api --from ./sportsfix-api.toml
ripuh remove sportsfix-api

ripuh sportsfix-api config
ripuh sportsfix-api validate
ripuh sportsfix-api status
ripuh sportsfix-api start
ripuh sportsfix-api stop
ripuh sportsfix-api restart
ripuh sportsfix-api logs --follow
ripuh sportsfix-api health

ripuh sportsfix-api deploy ./artifact.tar.gz
ripuh sportsfix-api releases
ripuh sportsfix-api rollback [release]
ripuh sportsfix-api prune

ripuh hooks list
ripuh hooks add ./hook.sh --event deploy.failed --app sportsfix-api
ripuh hooks remove <id>
ripuh hooks enable <id>
ripuh hooks disable <id>
ripuh hooks test <id>

ripuh updater status
ripuh updater process
```

## Privilege model

The normal CLI passes **semantic operations**, not arbitrary root commands, across the privilege boundary. `ripuh-priv` independently reloads trusted configuration and derives unit names/paths itself.

The `deploy` account can write only the upload ingress inside its SFTP chroot. It cannot obtain an interactive shell, control systemd, install hooks, or modify `/etc/ripuh`. The privileged updater opens deploy-owned payloads with no-follow semantics, copies them into root-controlled staging, and only then performs archive inspection/extraction.

Application service users are deterministically derived from application names and cannot be configured as `root` or another application's identity.

## Documentation and Git

The repository follows the SportsFix documentation/Git standards under [`docs/`](docs/). Architecture nodes use `ARCHITECTURE.md`; implementation maps use `IMPLEMENTATION.md`; AI-authored commits go through `scripts/agent_commit.py` and preserve the configured human reviewer identity.

## Snapshot validation

See [`MILESTONE_STATUS.md`](MILESTONE_STATUS.md) for exact scope and verification state. This execution environment does not contain a Rust toolchain, so this increment received static/security review and test authoring here; the previous Milestones 0–1 snapshot was confirmed by the user to pass `cargo build --all-targets` and `cargo test --all-targets`. Run those commands on this snapshot before installing it on a VM.
