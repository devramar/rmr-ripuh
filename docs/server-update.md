# Updating an existing server

Build/install the new workstation executable and package the Linux server:

```sh
./scripts/install
python3 scripts/package_release.py --product ripuh
ripuhdev example-remote update --server-package ./dist/ripuh/latest/linux-x64/ripuh_latest_linux-x64.tar.gz
```

Update resolves the existing profile and administrator credentials, probes the actual host for an existing RIPUH binary and supported Ubuntu runtime, checks the local package manifest and optional checksum sidecar, then transfers and verifies a SHA-256 snapshot in private staging. It invokes the existing `INSTALL` with `--skip-system-upgrade --non-interactive` and cleans up the staging directory. Interactive sudo can prompt; without a terminal sudo must already be available noninteractively.

No deployment key is generated or reauthorised, no host profile is rewritten, and no optional edge provider is selected or changed. The installer retains its existing key migration, prerequisites, SSH policy, updater and unit migration behaviour. With `--skip-system-upgrade`, the installer uses `dpkg-query` to check the five base dependencies. If all are installed, no apt command is run. If packages are missing, apt refreshes and installs only those packages with `--no-upgrade`; necessary dependency resolution can still change other packages. An incomplete package configuration or fatal query error stops the install. Optional edge installation remains a separate package-management operation. The installer does not explicitly regenerate host SSH keys; an observed one-time host-key change following an earlier VM reboot remains unexplained. SSH host-key verification is unchanged. Applications, release selection, edge state and persistent data remain under the ordinary replacement-safe installer contract. This is not an atomic system rollback mechanism. If interrupted, inspect the host and retry with the known package. Windows remote update awaits platform parity.
