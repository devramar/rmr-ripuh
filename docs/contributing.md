# Contributor guide

Start with the [architecture](../ARCHITECTURE.md) and [implementation map](../IMPLEMENTATION.md). Compose platform layers only when relevant. Keep platform integrations explicit and tests isolated from actual host mutation.

## Build and validate

```sh
./scripts/build
./scripts/build windows
./scripts/check
```

The default check cleans and short-circuits through the 10-step quality gate (including Windows MSVC check/link on non-Windows hosts). `./scripts/check 2 5` runs inclusive steps, `./scripts/check 2` resumes, and `--skip-windows` omits steps 9–10. Run `cargo fmt --all` before the gate. Cross-building does not demonstrate native Windows ACLs or SCM behaviour.

Test ownership: `tests/milestone_*.rs` cover original host subsystems; `tests/runtime_w4_1.rs` covers the unified runtime; `tests/windows_w*.rs` cover Windows adapters; `tests/workstation_w4_2*.rs` cover the hierarchical CLI, credentials, bootstrap, remote admin, service transactions, artifacts, version selection, execution history and native CLI. `examples/runtime_probe.rs` is a normal app used to verify account-home and release isolation. `scripts/acceptance_ubuntu.sh` is destructive and must run only on a disposable host.

## Package and install

```sh
python3 scripts/package_release.py --product ripuh
python3 scripts/package_release.py --product ripuhdev
./scripts/install
```

Products are independent under `dist/ripuh` and `dist/ripuhdev`, with versioned and copied `latest` surfaces. Build Linux host binaries on the oldest compatible Ubuntu baseline; Windows packages may be produced via `--platform windows`. `./scripts/update` reinstalls the local client; `./scripts/uninstall` preserves its profiles and keys unless `--purge`. `RIPUHDEV_INSTALL_DIR` overrides its default user-local destination.

Use [release gates](releasing.md) before claiming production readiness. Follow [documentation strategy](documentation%20strategy.md) and [Git strategy](git%20strategy.md); agent commits use `scripts/agent_commit.py` with the configured reviewer and explicit agent identity.
