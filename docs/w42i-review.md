# W4.2i review and acceptance evidence

Baseline: `788838d` (native CLI and administrator SSH extension). The developer reported successful W4.2a–h validation, including both h follow-ups. This review consolidates documentation, not a new deployment design. No functional changes are made to lifecycle, privilege, archive validation, or transport; the root workstation help wording is updated.

## What was reviewed

- Repository source inventory, module boundaries, source comments, CLI dispatch and high-risk paths: credentials, bootstrap, config transfer, privilege operations, artifact staging, activation/retention, native invocation tracking, installer and platform seams.
- Test inventory, packaging/installation scripts, release gate and disposable Ubuntu scenario.
- Four ArchGraph layers, current operational guides, original architectural documents and the approved specification vault.

This is a source/documentation consistency review, not a formal security audit or proof of absence of bugs. The static checks do not execute ArchGraph itself, compile Rust or exercise native SSH/systemd/SCM.

## Evidence and outstanding gates

| Area | Evidence | Still needed |
| --- | --- | --- |
| CLI, admin refs and guided Ubuntu bootstrap | Developer reported checks passing; fresh VM bootstrap worked | Candidate full gate, cancellation/host-key/package mismatch scenarios |
| Remote administration and registration | Developer reported passing checks and successful service registration | Candidate negative cases, interrupted transfer and failed provisioning review |
| File uploads and activation | Live dummy API deployed after same-mount staging correction | Candidate stdin, deploy-only CI, negative archive/transfer and restricted-account tests |
| Versions and execution history | Developer confirmed deferred/immediate selection and completed-history separation | Candidate automatic restart attribution and retention under contention |
| Native CLI and SSH | Developer confirmed interactive shell and native commands | Candidate local upload and compatibility scenario, exact packaged acceptance |
| Windows | Prior reported cross-target builds; partial native implementation | Real LTSC SCM, ACL, profile, reboot, broker and trusted recording tests; W5–W10 |

The complete `scripts/acceptance_ubuntu.sh` gate is not evidenced by those individual confirmations. It exercises native registration, stdin upload, sandboxed updater publication, selection/pruning, invocation tracking, immutable storage, replacement and purge; it simulates ingress publication locally, not the full remote SSH/SFTP path. See [release procedure](releasing.md) for the destructive opt-in.

## Review findings and follow-ups (not fixed in this increment)

| Priority | Finding | Next action |
| --- | --- | --- |
| Release blocker | `Cargo.lock` is not tracked at this baseline; strict release gate requires it. | Generate/review/commit lockfile on a Rust-equipped host. |
| Windows parity | SCM app wrapper and child share an identity; trusted execution history is unavailable. Native ACL/profile isolation and broker behavior require real host evidence. | Implement trusted Windows recording without granting app writes to authoritative summaries; run LTSC acceptance. |
| Recovery | Atomic publication is same-mount, but selection/state/native service operations are not one power-loss-durable transaction. Abrupt SSH/client or updater termination can leave private staging or partial provisioning. | Test interrupted operations on disposable hosts; plan crash reconciliation before claiming durable recovery. |
| Concurrent edits | Config commit revalidates under locks, but no revision token prevents two administrators from overwriting each other's edits. Per-app nonblocking locks can also reject a concurrent automatic upload. | Add conflict detection/retry semantics if needed; document quarantine/retry and inspect state before retry. |
| Historical code | `src/deployment/windows_release.rs` is an unreferenced copy of activation helpers (not declared in `src/deployment/mod.rs`). `HealthChecker`/`HealthConfig` remain for injected tests and legacy migration, not production probes. | Remove the duplicate helper only after verifying downstream use; keep or simplify the test seam in a separate code change. |
| Operational gaps | Existing environment editing and edge operations are not typed remote commands; use native SSH workflow. Remote release downloads remain disabled; Windows upload/typed admin remain gated. | Preserve explicit capability errors; track future extensions rather than implying parity. |
| Documentation packaging | Source README links to repository documentation, but distribution packages currently include only the limited README/changelog/license surface. | Consider bundling a compact operator guide in a later packaging increment. |

No sudo policy changes are recommended by default. Admin references are not stored passwords; the SSH shortcut opens an existing administrator session. Root-owned history and trusted environment boundaries should receive native negative tests before production use.

## Final candidate procedure

1. Apply the documentation commit and run `cargo fmt --all`, `./scripts/check`; run `python3 scripts/release_check.py` from a clean checkout with reviewed lockfile when producing a release candidate.
2. Build/install matching workstation and compatible Ubuntu server packages. On a separate disposable VM run the packaged `ACCEPTANCE_UBUNTU` script with explicit opt-in. Retain output and package digests.
3. On another clean VM exercise `ripuhdev util bootstrap`, `service create`, a plain archive upload and a stdin upload with explicit metadata, status/logs, deferred/immediate versions, `ssh` and equivalent native commands. Test cancellation and a failed native activation; distinguish a later crash from deployment failure.
4. Use an independent deploy-only identity to test upload without admin access, denied shell, revocation, malformed archive rejection and ready-last ordering. Verify application release/marker/history write denial and two-app home isolation with the runtime probe, including Java account-home behavior where relevant.
5. Record native Windows results separately. W4.2 Linux feature validation does not close Windows parity or the 1.0 release gates.
