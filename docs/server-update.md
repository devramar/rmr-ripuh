# Updating an existing server

Build/install the new workstation executable and package the Linux server:

```sh
./scripts/install
python3 scripts/package_release.py --product ripuh
ripuhdev my-server update --server-package ./dist/ripuh/latest/linux-x64/ripuh_latest_linux-x64.tar.gz
```

Update resolves the existing profile and administrator credentials, probes the actual host for an existing RIPUH binary and supported Ubuntu runtime, checks the local package manifest and optional checksum sidecar, then transfers and verifies a SHA-256 snapshot in private staging. It invokes the existing `INSTALL` with `--skip-system-upgrade --non-interactive` and cleans up the staging directory. Interactive sudo can prompt; without a terminal sudo must already be available noninteractively.

No deployment key is generated or reauthorised, no host profile is rewritten, and no optional edge provider is selected or changed. The installer retains its existing key migration, prerequisites, SSH policy, updater and unit migration behaviour. It can refresh prerequisite apt packages but does not request a full OS upgrade. Applications, release selection, edge state and persistent data remain under the ordinary replacement-safe installer contract. This is not an atomic system rollback mechanism. If interrupted, inspect the host and retry with the known package. Windows remote update awaits platform parity.
