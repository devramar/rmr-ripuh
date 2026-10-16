# Milestone status

Current package version: **0.6.0**
Implemented roadmap scope: **Milestones 0 through 6**

## Milestone 0 — repository foundation

Implemented:

- single Rust package/shared library;
- `ripuh` and `ripuh-priv` binaries;
- typed errors and trusted filesystem paths;
- `CommandSpec`, production command runner, recording fake;
- `PackageManager`, `UserManager`, `ServiceManager` seams;
- `ripuh version` and `ripuh doctor`;
- no shell-string command execution.

## Milestone 1 — application registry and services

Implemented:

- validated application identity/configuration;
- deterministic `ripuh-*` service users;
- `/etc/ripuh/apps` registry;
- generated guarded systemd units;
- status/start/stop/restart/enable/disable;
- journald logs;
- semantic `ripuh-priv` service boundary;
- `ripuh list/add/remove` and app management commands.

## Milestone 2 — artifact and release engine

Implemented:

- artifact filename/manifest schemas;
- SHA-256 verification;
- compressed/uncompressed/member bounds;
- traversal/absolute-path/link/special-file/duplicate rejection;
- root-controlled staging;
- normalized extracted permissions;
- immutable `releases/<id>` directories;
- atomic `current` symlink switch;
- deployment locking/history;
- release retention;
- manual deploy, release listing, prune, and rollback.

## Milestone 3 — health and automatic rollback

Implemented:

- injected health-check interface;
- HTTP loopback-only health policy;
- timeout/retry/delay handling;
- automatic rollback after restart/hook/health failure;
- restored-release health verification;
- degraded state when no healthy rollback is possible;
- transactional manual rollback that restores/verifies the prior current release if the requested target fails.

## Milestone 4 — trusted hooks

Implemented:

- root-owned copied hook registry;
- global/app event subscriptions;
- deterministic ordering;
- gate vs observer behavior;
- execution timeout;
- `updater` execution identity;
- bounded `RIPUH_*` context without app-secret injection;
- recursion-depth suppression;
- recursive updater execution rejected to avoid updater-lock deadlock;
- JSONL hook history;
- hook list/show/add/remove/enable/disable/test commands.

## Milestone 5 — automatic ingress

Implemented:

- restricted `deploy` account policy;
- SFTP chroot/no shell/no forwarding/no TTY;
- `payloads/` + `ready/` protocol;
- `ripuh-updater.path` and oneshot service;
- host-wide updater serialization;
- fixed-path artifact derivation;
- `O_NOFOLLOW`/regular-file checks on deploy-owned payloads;
- root-controlled stable copy before inspection;
- malformed ready-entry draining to prevent `DirectoryNotEmpty=` activation loops;
- quarantine + `rejection.json`;
- privileged updater status without weakening ingress directory permissions;
- generic `scripts/upload_artifact.py` client helper.

## Milestone 6 — Ubuntu installer

Implemented:

- thin `./INSTALL` bootstrap;
- Ubuntu detection;
- apt update/optional upgrade/package install;
- native binary installation;
- deploy/updater system users;
- managed filesystem layout/permissions;
- deploy authorized key installation;
- validated OpenSSH drop-in;
- validated sudoers policy;
- updater systemd unit installation/activation;
- rollback of managed SSH/systemd configuration files on activation failure where practical;
- idempotent rerun/upgrade behavior;
- reboot-required warning without automatic reboot;
- final `ripuh doctor` gate;
- Linux release packager.

## Security regressions covered in tests

The source test suite contains regression coverage for, among other cases:

- application/service-name injection;
- service-user escape to `root`;
- application path traversal;
- overlapping application roots;
- clobbering unrelated systemd units;
- archive traversal/special members;
- automatic health rollback;
- failed manual rollback restoration;
- first-release failure/degraded behavior;
- copied hook immutability and gate behavior;
- hook recursion suppression;
- invalid ingress checksum quarantine;
- deploy-owned symlink payload rejection;
- malformed directory ready-marker draining;
- nested updater rejection;
- generated SFTP/systemd host policy.

## Deliberately not implemented yet

These are subsequent roadmap milestones:

- Milestone 7: first-class Nginx edge routing;
- Milestone 8: Certbot/ACME/TLS management;
- Milestone 9: final 1.0 hardening/UX/packaging pass;
- multi-host orchestration;
- Windows runtime implementation.

Windows remains an architectural future target: platform-varying behavior is kept behind natural seams, but 0.6 is intentionally Ubuntu/Unix operational code.

## Verification state

The environment used to author this increment does not contain `rustc` or `cargo` and has no outbound package resolution, so the new Milestones 2–6 source could not be compiler-executed here. Validation performed here includes:

- shell syntax check for `INSTALL`;
- Python compilation for repository scripts;
- TOML parsing where applicable;
- Git whitespace checks;
- static privilege/process-spawn review;
- source security review around archive extraction, symlinks, ingress ownership, hooks, rollback, and installer transactions;
- authored unprivileged/fake-backed Rust regression tests.

The user previously confirmed the Milestones 0–1 baseline passed:

```bash
cargo build --all-targets
cargo test --all-targets
```

Run the same commands on this 0.6 snapshot before VM installation. Then exercise [`docs/quickstart.md`](docs/quickstart.md) on a disposable Ubuntu VM.
