# Milestone status

Current package version: **0.8.0**
Implemented roadmap scope: **Milestones 0 through 8**.

The last user-verified compiler gate was RIPUH 0.6.1: `cargo build --all-targets` and `cargo test --all-targets` both passed. The 0.8.0 increment must receive the same local compiler/test gate because the authoring environment does not contain a Rust toolchain.

## Milestones 0–6 — deployment platform foundation

Implemented and previously exercised through the Rust test suite:

- one shared Rust package building `ripuh`, `ripuh-priv`, and `ripuhdev`;
- typed/domain validation and DI-friendly command execution;
- app registry, dedicated service users, guarded systemd units and journald access;
- hostile artifact validation, immutable releases and atomic `current` activation;
- HTTP health checks, automatic rollback, degraded-state reporting and manual rollback;
- trusted root-owned lifecycle hooks with gate/observer behavior and recursion protection;
- restricted SFTP ingress, ready-marker protocol, systemd.path activation and quarantine;
- clean Ubuntu bootstrap/repair, deploy/updater accounts, sudo/SSH policy and `doctor`;
- workstation host profiles, user-only per-host deployment keys, `init`, `authorise`, `unauthorise`, `test`, and `upload`.

## Milestone 7 — first-class Nginx edge

Implemented:

- optional `sudo ripuh install nginx` module;
- module marker/state under `/etc/ripuh/modules`;
- validated hostnames and loopback-only HTTP upstreams;
- root-owned route registry under `/etc/ripuh/edge/routes`;
- generated `/etc/nginx/conf.d/ripuh.conf`;
- API/streaming-friendly proxy defaults including forwarded headers, upgrades and buffering disabled;
- route add/edit/show/remove/list/status commands;
- transactional route/config updates using `nginx -t` before reload;
- repair/reinstall explicitly reloads an already-running Nginx;
- `doctor` verifies module command, generated config, route registry and service state;
- `ripuhdev init --nginx` and interactive Nginx opt-in.

## Milestone 8 — automatic TLS

Implemented:

- optional `sudo ripuh install auto-tls --email ...` module, implying Nginx;
- Certbot installed through the platform package manager;
- HTTP-01 webroot owned by RIPUH;
- Certbot `certonly --webroot` issuance per auto-TLS route;
- stable `/etc/letsencrypt/live/<host>/...` paths referenced by generated Nginx config;
- HTTP ACME challenge handling and HTTP→HTTPS redirect after certificate availability;
- RIPUH-owned Certbot deploy hook that validates/reloads Nginx;
- RIPUH renewal service/timer scheduled twice daily with randomized delay;
- explicit `ripuh edge tls issue` and `ripuh edge tls renew [--dry-run]` commands;
- automatic certificate issuance as part of transactional `--tls auto` route creation;
- `ripuhdev init --auto-tls --tls-email ...` plus interactive opt-in/email prompt;
- `doctor` validates Certbot integration and timer state.

## Distribution and lifecycle work delivered with 0.8

Implemented:

- independent `dist/ripuh/` and `dist/ripuhdev/` product trees;
- versioned and copied `latest/<runtime>/` distribution surfaces;
- packaged `ripuhdev` with sibling `install`, `update`, and `uninstall` scripts;
- source `./scripts/install`, `./scripts/update`, `./scripts/uninstall` workflow;
- local uninstall preserving profiles/keys unless `--purge` is supplied;
- `sudo ripuh uninstall` preserving managed app/config/release data for replacement upgrades;
- `sudo ripuh uninstall --purge` for destructive RIPUH workload/state removal;
- external Nginx/Certbot packages deliberately retained during purge to avoid deleting shared system software.

## Next roadmap boundary

### 0.9 / Milestone 9

Production hardening and acceptance work, including disposable clean-VM acceptance testing, interrupted-upgrade recovery, permissions/sandbox review, packaging/upgrade fixtures, observability polish, and 1.0 documentation/release criteria.

### 1.0

Supported Ubuntu small-host deployment platform.

### 1.1

Cryptographically signed deployments. SSH deployment identities remain the transport-authentication layer; release signing will provide an independent authorisation layer over exact artifact bytes and release metadata.
