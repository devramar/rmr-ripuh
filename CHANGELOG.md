# Changelog

## 1.0.0 — 2026-10-16

RIPUH 1.0 establishes the supported Ubuntu small-host deployment platform.

### Server platform

- Validated application registry with deterministic per-app Unix identities.
- Hardened generated systemd units and journald-based logs/status.
- SHA-256 checked, hostile archive validation with bounded extraction.
- Immutable releases, atomic release activation, health checks, rollback and retention.
- Trusted root-owned lifecycle hooks with gate/observer semantics.
- Restricted SFTP ingress, `.ready` completion markers, `systemd.path`, quarantine and no-follow opens.
- Idempotent Ubuntu bootstrap/repair, `doctor`, replacement-safe uninstall and destructive purge.
- Optional first-class Nginx edge routing with transactional generated configuration.
- Optional Certbot HTTP-01 issuance/renewal without allowing Certbot to own RIPUH's Nginx config.

### Workstation client

- `ripuhdev` host profiles and per-workstation Ed25519 deployment identities.
- One-time privileged VM bootstrap/authorisation without persisting administrator credentials.
- Restricted connection testing and artifact/checksum/ready uploads.
- Independent source/package install, update and uninstall lifecycle.

### 1.0 release hardening

- Expanded systemd sandboxing for applications and the automatic updater.
- Repeatable `scripts/release_check.py` quality/release gate.
- Destructive disposable-Ubuntu acceptance workflow for install → deploy → rollback → replace → purge.
- Split `dist/ripuh` and `dist/ripuhdev` distributions include license/changelog/readme material.
- Code-first documentation policy: Rust modules explain local invariants; ArchGraph is reserved for cross-cutting architecture.

## 1.1 — planned

- Cryptographic deployment signing, separate from SSH transport authentication.

## Windows W2 development increment

- Native SCM app lifecycle and virtual service identities; local manual staging only.
- Cross-target Windows server ZIP packaging from Linux.
- Fixed noninteractive Git checks and per-file shell syntax verification.

## Windows W3 development increment

- Persistent LocalSystem `Ripuh.Host` SCM service and local typed named-pipe broker.
- Windows app mutations use the broker, with no direct CLI fallback.
- Inclusive check-script step ranges, with existing `--skip-windows` precedence.
- Native LTSC acceptance remains required.

## W4.1 — unified runtime (unreleased beta)

- Shared `active-release` marker and validated launch target on Linux and Windows; no migration or unmanaged-directory fallback.
- Native Linux `ripuh-host` uses `exec` under systemd's app identity; Linux packages/installers now include it.
- Private Linux passwd homes and Windows native profile/known-folder verification replace the custom app data variable.
- Explicit release directory permissions prevent restrictive updater umasks from blocking execution.
- Runtime acceptance probe, two-account isolation procedure and updated disposable Ubuntu acceptance checks. Developer and native acceptance pending.

## W4.2c — guided workstation bootstrap (unreleased beta)

- Password-first guided Ubuntu bootstrap with OpenSSH host trust, optional existing key or agent authentication and key/sudo verification.
- Local package manifest/runtime/checksum preflight, disabled remote download choices and explicit transaction confirmation.
- Delayed profile publication until restricted SFTP verification; optional cached runtime and administrator references.
- Updated offline machine-setup guide; explicit flag-based bootstrap preserved.


## W4.2d — typed remote administration (unreleased beta)

- Linux remote host diagnostics, service listing, application lifecycle, log streaming, configuration display and validation through the existing server CLI.
- Typed requests, shell argument quoting, separate administrative and deployment access, explicit sudo and SSH failures, and remote exit-code propagation.
- Private, checksummed stdin-based TOML transfer and cleanup building block for W4.2e; no service-creation CLI yet.
- Windows remote administration gated pending W6. Existing application HTTP checks remain until W4.2e.

### W4.2e (development)

- Linux service create/add/remove, editor-driven config edit, initial private environment input, read-only server preflight and startup policy.
- Retire HTTP application health probes and health hooks; preserve native transaction recovery.
- Server and workstation upgrade required; verification pending.


### W4.2f (development)

- Transparent gzip tar file/stdin preparation, UTC release IDs and optional version, runtime, git commit and build label.
- Preserve existing canonical bytes and source archive/checksum; private temporary snapshots and ready-last restricted uploads.
- Validate target rather than workstation runtime; check gzip completion and reject archive path/type/collision errors.
- Developer and native verification pending.

## W4.2g–h (development)

- Explicit version selection validated by the developer on the Ubuntu VM.
- Linux native invocation binding, last-run status and exit-code reporting; bounded root-controlled summaries and owned-unit upgrade without forced restart.
- Developer validated Linux execution history. Follow-up separates live running state from the last completed outcome; automatic restarts preserve previous exit status. Legacy running-only summaries report Unknown.
- No application probes or sudo configuration changes. Trusted Windows history remains outstanding.

## W4.2h — Native CLI and administrator shell extension

- Add `ripuhdev <server> ssh`, reusing stored/overridden administrator references without automatic sudo, platform probing or forwarding defaults.
- Align native service management and application configuration commands with the workstation hierarchy, retaining legacy native spellings.
- Share ordinary archive and stdin preparation with native synchronous deployment. Preserve restricted SFTP as the workstation upload path.
- Reserve new CLI namespaces for registrations, retain explicit native addressing for legacy names, and extend contextual help and regression/native acceptance coverage.

## W4.2i — documentation consolidation (unreleased beta)

- Four-layer ArchGraph and source ownership maps; current operator and contributor guides.
- Reconciled native CLI, retired health probes, runtime/execution history and platform status.
- Record validated Linux workflow and remaining release/native acceptance gates. No runtime behavior changes.
