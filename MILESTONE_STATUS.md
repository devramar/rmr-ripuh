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
- automatic/manual rollback and degraded-state reporting (original HTTP probes retired in W4.2e);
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

## W4.2c — Guided password-first bootstrap (native bootstrap verified)

`ripuhdev util bootstrap` with no arguments guides Ubuntu x64/arm64 onboarding, using OpenSSH password/key/agent authentication, host trust, platform and package preflight, optional key creation/authorisation, separate key and sudo verification, module selection and explicit confirmation. Only local distributions are selectable. New host profiles (with cached runtime and optional credential references) are committed after installation and restricted SFTP verification. Explicit flag-based bootstrap remains supported. Confirmed failures retain keys and partial server changes for retry; Windows server bootstrap is not implemented. The developer confirmed successful guided bootstrap on a fresh VM. Windows bootstrap remains outstanding.


## W4.2d — Typed remote administration transport (developer verification passed)

The workstation maps typed host/app requests onto the installed server CLI over administrative SSH: doctor, service list, status, start/stop/restart, logs (including follow/lines/since), config show, and validate. Capture without a PTY is available for read-only requests; live commands stream stdout/stderr with bounded diagnostic retention. Linux elevation is explicit; redirected/noninteractive execution uses sudo -n. Remote command codes propagate, with 77 reserved for sudo preflight failure and 255 for SSH failure. Transport refuses the restricted deployment user or keys under the deployment-key directory. Windows remote administration is explicitly gated on W6 SSH integration. An internal registration transfer primitive stages bounded TOML via SSH stdin, verifies SHA-256, uses private remote files, and attempts cleanup on normal error/success paths. Hard interruption or lost connectivity can leave a private temporary directory; failed cleanup is reported. No new server binaries are required. Service creation/editing/removal, startup policy, removal of HTTP health checks and broader transaction semantics remain W4.2e. Regression tests supplied; developer reports compilation and tests passed. Native service-creation acceptance moves to W4.2e.

## W4.2e — Service management and retirement of application probes (developer verification passed)

Linux remote service create/add/remove, optional initial environment input, server-generated TOML, private local editor drafts, read-only preflight, explicit confirmation, configuration edit and startup policy are implemented. A registration failure attempts cleanup of only transaction-created resources and reports residuals. Config edits preserve storage and service identity; no implicit restart. Existing [health] is reported as retired and omitted when config is rewritten. New [health] definitions and health hook registrations are rejected; no HTTP checker/dependency or active health command remains. Native lifecycle failures continue to trigger transaction rollback. Historical injectable deployment test seam remains; production uses no probing. Windows remote administration and native editing/startup-policy parity remain gated on W6. Edge routing is not provisioned by service creation; guidance is provided, and existing server edge commands remain separate. Initial environment files may be supplied, but editing existing environment files remotely is not implemented. Developer reports validation passed. Native upload acceptance moves to W4.2f.


## W4.2f — Transparent artifact preparation (native deployment validated)

Application-scoped uploads accept ordinary gzip tar files or stdin, with a private bounded local snapshot, optional release/version/git/runtime/configuration metadata, cached or explicit target runtime, collision-resistant UTC IDs, and unchanged original build output. Existing manifests and archive bytes are preserved after validation; supplied metadata is treated as assertions. Source checksums are verified and canonical checksum/ready sidecars use private temporary directories. Shared archive inspection now validates against the target runtime (not the workstation), checks gzip completion, limits paths and rejects file/directory collisions. The existing server wire format and restricted SFTP boundary are unchanged. Upload completion is not deployment completion. Legacy profiles without runtime need an explicit runtime for ordinary archives; no administrative probe is performed. Windows ingress remains W6-dependent. Developer reports the uploaded dummy API is live after the EXDEV fix. Full stdin/negative-input acceptance remains for W4.2i.


### W4.2f native deployment fix — native verification passed

A successful ordinary archive upload to Ubuntu exposed `EXDEV` during release publication. The engine previously extracted on Linux under the global state staging directory, then renamed into the application tree. Separate mounts (including systemd sandbox writable mounts) can make this impossible even on one disk. Both platforms now extract under the destination release parent and publish by atomic rename; archive spooling stays in the global staging directory. Added isolated engine regression tests and extended the disposable Ubuntu acceptance script to deploy its second release via the real automatic updater. Rebuild and reinstall the server distribution; repeat the failed deployment. Developer confirmed the dummy API is live and accessible after rebuilding/reinstalling with the fix.

## W4.2g — Explicit version management (developer verification passed)

The server and workstation expose `version list/current/set <release> [--restart-now]` with typed administrative requests. Deferred selection atomically updates `active-release` without starting or restarting the service. Immediate selection reuses the existing rollback transaction, including native failure recovery. The selected and inferred running release are reported independently; Linux uses a native invocation ID captured before changing the marker, with cwd corroboration. Unknown identity is explicit after an unobserved restart or on platforms without a suitable observation. Root-controlled selection pins protect all potentially live releases until a successful managed stop/restart. Recovery candidates survive explicit and automatic prune even above the retention target. Version operations and lifecycle mutations share per-application locks. Native Windows version operations are wired to the broker; remote Windows remains gated on W6. Native exit-history attribution remains W4.2h. Developer confirmed native version selection works. Rebuild and install both server and workstation. See `docs/version-management.md`.


## W4.2h — Native execution history (Linux developer verification passed, including CLI extension)

Linux application units now bind each native systemd invocation to its exact release before launch, then record the native termination result. The launcher still replaces itself with the application. Trusted, bounded per-release summaries expose last run status and exit code in version listings, including explicit unknown results for pre-existing or interrupted records. Native automatic restarts are tracked. Pruning removes corresponding summaries; version selection remains conservative. Installation migrates exact previously generated units without restarting services. Upgrade both packages; restart an existing application once to start collecting history. No probes or changes to sudo policy. Windows remains unknown pending a trusted SCM recording path; an app-account-writable summary is not authoritative. Regression and native acceptance extensions are supplied, not executed here. See `docs/execution-history.md`.

Developer confirmed W4.2h execution tracking works. Follow-up: live invocation binding and completed summaries are now independent; automatic restart preserves the prior completed outcome and exit code. Version listings add a dedicated RUNNING column; legacy running-only summaries report Unknown. Added regression coverage and updated native acceptance to require a failed invocation followed by a live automatic restart. Rebuild the server distribution; no unit changes or application recreation required. Developer confirmed the completed-history refinement works as intended.

W4.2h CLI extension: `ripuhdev <server> ssh` opens a normal administrator login shell using the resolved stored/overridden credential references, without a remote command, platform probe, sudo or a persistent connection. Deployment accounts and RIPUH-owned deployment keys remain excluded. Native `ripuh service list/add/create/remove`, `<app> config show/edit`, and `<app> upload` mirror workstation syntax; local uploads synchronously prepare and deploy through native privilege boundaries, not SFTP. Existing native spellings remain accepted for existing clients and scripts. New reserved names cannot be registered; pre-existing registrations can be addressed with `ripuh application <name> <command>`. Linux editor flows use the existing server template/validation/provisioning operations. Windows still has its existing environment/config editing and lifecycle capability gates; a plain SSH shell is only an OpenSSH convenience, not W6 parity. No sudo policy changes. Upgrade both binaries. See `docs/native-cli.md`; Developer confirmed the native CLI/SSH extension works as intended. Full packaged disposable-host acceptance is still not evidenced.

## W4.2i — Acceptance and documentation

Documentation consolidation completed against validated `788838d`. Four ArchGraph layers, source navigation and current operational guidance are reconciled. Linux W4.2a–h and both h refinements are developer-validated (fresh VM bootstrap, live dummy API, release selection, execution history and interactive SSH). The exact candidate full check, destructive packaged Ubuntu gate, detailed negative/security scenarios and native Windows acceptance remain outstanding; do not infer those passes. See `docs/w42i-review.md`. Windows trusted recording, W5–W10 and release gates remain open.

## E1 — Pluggable edge providers (Linux)

E1a–E1f implemented. The operator validated packaged Linux Nginx routing, remote updates, Nginx/Cloudflare unplug and reattach, retained routes, Cloudflare public HTTPS, live route changes and credential isolation. E1f automated validation passed on `afb4c9a` (177 tests, all nine local Zup checks), followed by native update, unchanged SSH host public keys and installed package inventory, route integrity, root/non-root diagnostics, deliberate ingress drift rejection, referenced application removal protection and reboot recovery. Bootstrap option conflicts were rejected and CLI guidance was approved. E1g records evidence and outstanding native gates; fresh Cloudflare bootstrap, native Certbot issuance/renewal, distinct public origins and full purge remain unverified on a real host. See `docs/e1-acceptance.md`. E1 closure requires explicit operator acceptance of any remaining deferrals. This does not establish Windows native acceptance or a 1.0 release.
