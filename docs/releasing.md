# Releasing RIPUH

RIPUH 1.0 uses two release gates: a source/build gate and a destructive disposable-host gate.

## Development gate

Before the stricter release gate, `./scripts/check` is the normal local verification entrypoint. It cleans the workspace, short-circuits on the first failed step, runs native formatting/Clippy/build/tests, validates repository scripts, and on Linux/macOS also checks and links the Windows x64/MSVC target through `cargo-xwin`. `./scripts/build [platform]` is the matching platform-aware build entrypoint.

## 1. Source and distribution gate

Run from a clean checkout when producing a release. `Cargo.lock` must already be generated, reviewed, and committed:

```bash
python3 scripts/release_check.py
```

The gate runs:

1. `git diff --check`;
2. `cargo fmt --check`;
3. Clippy across all targets/features with warnings denied;
4. release build across all targets;
5. the full Rust test suite;
6. Python and Bash syntax checks;
7. version-alignment checks;
8. split `dist/ripuh` + `dist/ripuhdev` packaging;
9. manifest/artifact/checksum verification;
10. split-product latest-surface verification;
11. source-worktree cleanliness before and after the gate.

Use `--product ripuhdev` when intentionally producing only the workstation product on a supported non-Linux development host.

RIPUH is an application rather than a library. Commit the Cargo-generated `Cargo.lock` for reproducible release dependency resolution. The release gate refuses to run without it rather than silently resolving a fresh dependency graph during a release.

### Server build baseline

The 1.0 server package contains host-linked GNU/Linux binaries; it is not yet a musl/static portability contract. An artifact built on a newer non-Ubuntu distribution may depend on a newer glibc than the target VM provides. `release_check.py` warns when the server product is packaged on a non-Ubuntu Linux host.

For an official 1.0 VM/server release, build on the oldest Ubuntu baseline you intend to support (or a CI image representing it), then run the disposable Ubuntu acceptance gate against that package. `ripuhdev` can still be packaged independently on its supported workstation platform.

## 2. Disposable Ubuntu acceptance gate

The acceptance script is deliberately destructive and refuses to run without an explicit opt-in. Run it only on a throwaway Ubuntu VM or image.

An extracted `dist/ripuh/...` server archive includes `ACCEPTANCE_UBUNTU` beside `INSTALL`, `ripuh`, and `ripuh-priv`:

```bash
sudo RIPUH_ACCEPTANCE_DISPOSABLE=YES ./ACCEPTANCE_UBUNTU
```

The scenario exercises clean install and doctor, native hierarchical registration, plain stdin upload, sandboxed automatic ingress, deferred/immediate version selection and pruning, persistent home and release-write denial, native execution attribution and exit-code-7 automatic restart, replacement uninstall/reinstall, and full purge. It locally publishes ingress payloads as the deploy identity; this is not a workstation SSH/SFTP test. The separate workstation acceptance checklist is in [W4.2i review](w42i-review.md).

This test intentionally does not configure public DNS, Nginx or ACME. Edge/TLS behavior remains covered by unit/integration tests because a deterministic public HTTP-01 acceptance test needs external DNS/network fixtures.

## Release evidence

For a production tag, collect evidence from the exact commit that will be tagged and retain:

- the clean release-check output;
- the disposable Ubuntu acceptance output;
- the commit/tag used for packaging;
- SHA-256 sidecars emitted under `dist/`.

Artifact signing is intentionally a 1.1 concern and is separate from these checks.
