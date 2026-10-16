# Milestone status

Current package version: **0.6.1**
Implemented roadmap scope: **Milestones 0 through 6**, including the Milestone 6 workstation/bootstrap UX (`ripuhdev`).

## Milestone 0 — repository foundation

Implemented:

- single Rust package/shared library;
- `ripuh`, `ripuh-priv`, and now `ripuhdev` binaries;
- typed errors and trusted filesystem paths;
- `CommandSpec`, production command runner, recording fake;
- `PackageManager`, `UserManager`, `ServiceManager` seams;
- `ripuh version` and `ripuh doctor`;
- no shell-string execution for normal local host commands.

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
- privileged updater status without weakening ingress directory permissions.

The old Python upload helper has been retired in favor of `ripuhdev upload`, which speaks the same ready-marker protocol.

## Milestone 6 — Ubuntu installer and workstation bootstrap

Server/bootstrap implemented:

- thin `./INSTALL` entrypoint;
- Ubuntu detection;
- apt update/optional upgrade/package install;
- native binary installation;
- deploy/updater system users;
- managed filesystem layout/permissions;
- validated OpenSSH drop-in;
- validated sudoers policy;
- updater systemd unit installation/activation;
- rollback of managed SSH/systemd configuration files on activation failure where practical;
- idempotent rerun/upgrade behavior;
- reboot-required warning without automatic reboot;
- final `ripuh doctor` gate;
- Linux server release packager.

Deployment-identity management implemented:

- root-owned `/etc/ripuh/deploy_keys` named public-key registry;
- generated restricted OpenSSH `deploy_authorized_keys` output;
- `ripuh deploy-keys list/add/remove`;
- exact-name idempotency and refusal to silently replace a named identity with different key material;
- migration of the 0.6 flat authorized-key file into `legacy`, `legacy-2`, ... identities during reinstall/upgrade;
- one public key per workstation/CI identity; no server-side deployment private keys.

`ripuhdev` implemented:

- user-scoped host profiles;
- explicit `--identity` display/identity name rather than inferring workstation usernames;
- Ed25519 deployment key generation;
- Unix `0700` config/key directories and `0600` private keys;
- refusal to use Unix private keys with group/other permission bits;
- `ripuhdev init` one-command remote bootstrap using one-time admin SSH access;
- admin access through direct user/key arguments or an SSH config alias;
- admin credentials never persisted in the profile;
- local server-package discovery or explicit `--server-package`;
- remote server-package SHA-256 verification before `INSTALL`;
- `authorise` / `unauthorise` for additional workstation identities;
- restricted-SFTP `test` command;
- native `upload` command that uploads payload/checksum then `.ready` last;
- checksum verification when an existing sidecar is present and temporary sidecar creation when absent;
- `hosts`, `host add/show/remove`, and `identity list/create/remove` management commands;
- Linux `ripuhdev` binary emitted beside server artifacts by `scripts/package_release.py`.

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
- generated SFTP/systemd host policy;
- named deployment-key rendering/revocation;
- refusal to silently replace a deployment identity;
- host profiles excluding admin credentials;
- ready-marker-last `ripuhdev upload` command ordering;
- one-time administrator authorisation flow;
- remote installer invocation carrying the explicit deployment identity.

## Subsequent roadmap

- **Milestone 7 / 0.7:** first-class Nginx edge routing;
- **Milestone 8 / 0.8:** Certbot/ACME/TLS management;
- **Milestone 9 / 0.9:** final 1.0 hardening/UX/packaging and acceptance pass;
- **1.0:** supported Ubuntu small-host release;
- **1.1:** cryptographic artifact/deployment signing, deliberately separate from SSH transport identities.

See [`docs/roadmap.md`](docs/roadmap.md).

Multi-host orchestration and Windows runtime implementation remain later work. Windows remains an architectural future target: platform-varying behavior is kept behind natural seams, but current operation is intentionally Ubuntu/Unix first.

## Verification state

The authoring environment for this increment does not currently contain `rustc` or `cargo`. Static checks performed here include:

- shell syntax validation for `INSTALL`;
- Python compilation for repository scripts;
- TOML parsing;
- Git whitespace checks;
- source review of workstation key permissions, SSH argument construction, remote bootstrap cleanup, server public-key rendering, and ready-marker ordering;
- authored fake-backed/temp-filesystem regression tests for the new Milestone 6 workstation surface.

The user confirmed the previous 0.6.0/fix1 snapshot passed the full Rust build/test suite through Milestone 5 after the fixture checksum fix. Run:

```bash
cargo build --all-targets
cargo test --all-targets
```

on this 0.6.1 snapshot before placing it on a VM, then exercise [`docs/quickstart.md`](docs/quickstart.md) against a disposable Ubuntu host.
