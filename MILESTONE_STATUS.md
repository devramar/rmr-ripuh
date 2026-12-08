# Milestone status

Current package version: **1.0.0**
Implemented roadmap scope: **Milestones 0 through 10**.

The 0.8.0 increment was user-verified with successful `cargo build --all-targets`, `cargo test --all-targets`, and distribution packaging. The 1.0 increment adds release hardening and must pass the new strict release gate plus disposable-Ubuntu acceptance before the production tag is cut.

## Milestones 0–6 — deployment platform foundation

Implemented:

- one Rust package building `ripuh`, `ripuh-priv`, `ripuh-host`, and `ripuhdev`;
- typed validation and DI-friendly structured command execution;
- app registry, deterministic dedicated service users and guarded systemd units;
- hostile artifact validation, immutable releases and atomic `active-release` activation;
- HTTP health checks, automatic/manual rollback and degraded-state reporting;
- trusted root-owned hooks with gate/observer behavior and recursion protection;
- restricted SFTP ingress, ready markers, systemd.path activation and quarantine;
- clean Ubuntu bootstrap/repair, sudo/SSH policy and read-only `doctor`;
- workstation profiles, per-workstation deploy identities, bootstrap/authorise/test/upload.

## Milestone 7 — optional Nginx edge

Implemented validated loopback routes, root-owned generated Nginx configuration, transactional `nginx -t` + reload behavior, repair/status/doctor integration, and `ripuhdev init` opt-in.

## Milestone 8 — optional automatic TLS

Implemented Certbot HTTP-01 webroot issuance, stable certificate paths, HTTP→HTTPS generation, RIPUH-owned renewal timer/deploy hook, explicit issue/renew commands, and `ripuhdev init` opt-in.

## Milestone 9 — production hardening

Implemented in the 1.0 pass:

- conservative systemd sandboxing for application services and the updater;
- code readability/trust-boundary review of installer, privilege, updater, hooks, deployment and workstation paths;
- repeatable `scripts/release_check.py` gate using rustfmt, Clippy, release build/tests, packaging/checksum validation and source cleanliness;
- destructive `scripts/acceptance_ubuntu.sh` scenario covering clean install, deploy, rollback, replacement uninstall/reinstall and purge;
- server/workstation distribution metadata and documentation/license payloads;
- explicit release evidence expectations in `docs/releasing.md`.

## Milestone 10 — 1.0 release cut

Implemented:

- package version **1.0.0**;
- MIT license and changelog;
- documentation reduced to code-first local explanation plus genuinely high-level ArchGraph nodes;
- 1.0 roadmap/status/readme alignment;
- release checks for version drift and split distribution integrity;
- new regression tests for the application/updater systemd hardening contract.

## Required final release evidence

Run on the release candidate:

```bash
python3 scripts/release_check.py
```

Then run the packaged `ACCEPTANCE_UBUNTU` script on a disposable Ubuntu VM with the explicit destructive opt-in described in `docs/releasing.md`.

## Next roadmap boundary — 1.1

Cryptographically signed deployments. SSH deployment identities remain transport authentication; release signing will independently authorise exact artifact bytes and release metadata.

## Windows platform workstream — W0/W1

Implemented on `feature/2026/11/windows-w0-w1`:

- explicit Linux/Windows host-platform identity and isolated platform path fixtures;
- Windows production paths under Program Files/ProgramData;
- Windows Administrator/build-floor/OpenSSH bootstrap foundation;
- Windows-aware read-only doctor with later milestones represented as warnings;
- `ripuhdev host probe` remote platform discovery cached in host profiles;
- native PowerShell install/uninstall wrappers and `windows-x64` server ZIP packaging;
- Unix-only `libc` dependency gating so shared code is cleaner for Windows target checks.

W2 adds native SCM application lifecycle, a per-app virtual service account and `ripuh-host.exe` with Job Object containment. W3 adds the persistent local privileged broker. W2 and W3 passed the developer 10/10 pipeline; native Windows verification is pending. W4 adds manual immutable release deployment via the broker and protected ACL roots. W4.1 unifies activation and the working-directory launcher, introduces Linux account homes and verifies Windows account profiles. W4/W4.1 compiler, native runtime and ACL acceptance are pending; W5 (automatic ingress) follows. See `docs/windows-support.md` for the acceptance sequence.

## Developer verification tooling

The source workflow now has two canonical developer entrypoints:

- `scripts/build [platform]` builds the current host by default and cross-builds `windows` x64/MSVC through `cargo-xwin` from Linux/macOS;
- `scripts/check` cleans and short-circuits through formatting, native check/Clippy/build/tests, script syntax, Windows `cargo xwin check`, and a linked Windows cross-build.

The Windows cross-target path is part of the default check on non-Windows developer hosts so target-specific warnings and platform leaks are caught before Windows milestones advance.

## W4.2a — Workstation CLI restructuring (developer verification passed)

Host-first CLI routing, contextual help and embedded quickstart implemented in this working tree; existing profile, explicit bootstrap, deployment identity and canonical upload operations are reused. Future commands are parsed but return explicit pending errors. The developer reported all checks passed after applying W4.2a. Native acceptance remains outstanding.


## W4.2b — Administrative credentials (developer verification passed)

Optional host-scoped administrator username/key-path references, store/show/forget, CLI overrides, alias/bypass handling, explicit key permission checks, and non-clobber Ed25519 generation are implemented. The CLI quickstart is now a separate terminal-paged new-machine guide. Existing explicit bootstrap, platform probe and identity authorisation/revocation resolve credentials; routine deployment access is unchanged. Unix profile modes and Windows user/system/administrator ACL protection are implemented; Windows native ACL and OpenSSH acceptance remain outstanding. The developer reported W4.2b validation passed on the dafc071c baseline.

## W4.2c — Guided password-first bootstrap (verification pending)

`ripuhdev util bootstrap` with no arguments guides Ubuntu x64/arm64 onboarding, using OpenSSH password/key/agent authentication, host trust, platform and package preflight, optional key creation/authorisation, separate key and sudo verification, module selection and explicit confirmation. Only local distributions are selectable. New host profiles (with cached runtime and optional credential references) are committed after installation and restricted SFTP verification. Explicit flag-based bootstrap remains supported. Confirmed failures retain keys and partial server changes for retry; Windows server bootstrap is not implemented. Offline regression tests are supplied; Rust and native SSH acceptance are pending. W4.2d–i remain open.
