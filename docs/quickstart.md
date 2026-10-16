# RIPUH 0.6.1 Practical Quickstart

This guide targets a disposable Ubuntu VM and a Linux developer workstation. Milestones 7–8 (Nginx and automatic TLS) are intentionally not part of this snapshot yet.

## 1. Build RIPUH

From the RIPUH repository on Linux:

```bash
cargo build --all-targets
cargo test --all-targets
python3 scripts/package_release.py
```

Typical x64 output:

```text
dist/
├── ripuh_0.6.1_linux-x64.tar.gz
├── ripuh_0.6.1_linux-x64.tar.gz.sha256
├── ripuh_0.6.1_linux-x64/
└── ripuhdev_0.6.1_linux-x64
```

The server archive contains `ripuh`, `ripuh-priv`, `INSTALL`, and `manifest.json`. `ripuhdev` is deliberately separate and belongs on the workstation, not the managed VM.

Install the workstation client somewhere on `PATH` if desired:

```bash
install -m 0755 dist/ripuhdev_0.6.1_linux-x64 ~/.local/bin/ripuhdev
```

## 2. Turn an existing Ubuntu VM into a RIPUH host

You need one existing administrator SSH route to the VM. This is bootstrap-only access; RIPUH does not persist it.

If you use a direct username/key:

```bash
ripuhdev init sportsfix-prod \
  --host 20.30.40.50 \
  --identity devramar \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

If your normal `~/.ssh/config` already contains the privileged route:

```bash
ripuhdev init sportsfix-prod \
  --host 20.30.40.50 \
  --identity devramar \
  --admin-ssh-host sportsfix-prod-admin
```

When invoked from the repository root, `ripuhdev` discovers the newest `dist/ripuh_*.tar.gz` server package. Otherwise add:

```text
--server-package /path/to/ripuh_0.6.1_linux-x64.tar.gz
```

`ripuhdev init` performs the entire trust/bootstrap sequence:

1. writes the local `sportsfix-prod` profile;
2. generates a dedicated Ed25519 identity named `devramar` if one does not already exist;
3. ensures the private key is accessible only by the current Unix user;
4. creates a random remote bootstrap directory through the supplied admin SSH route;
5. uploads the RIPUH server bundle and **public** deployment key;
6. verifies the server-bundle SHA-256 on the VM;
7. invokes remote `INSTALL --deploy-identity devramar` through sudo;
8. deletes the remote bootstrap directory;
9. tests the resulting restricted SFTP connection as `deploy`.

The private deployment key never leaves the workstation. The admin SSH credential is not written to the host profile.

Local state is normally:

```text
~/.config/ripuh/
├── hosts/
│   └── sportsfix-prod.toml
└── keys/
    └── sportsfix-prod/
        ├── devramar
        └── devramar.pub
```

## 3. Verify host/bootstrap state

On the VM:

```bash
ripuh doctor
ripuh deploy-keys list
systemctl status ripuh-updater.path
```

From the workstation:

```bash
ripuhdev test sportsfix-prod
```

## 4. Register an application

A SportsFix-style application definition:

```toml
schema = 1
name = "sportsfix-api"
description = "SportsFix public API"
install_root = "/opt/ripuh/apps/sportsfix-api"
entrypoint = "SportsFix.Api"
service_user = "ripuh-sportsfix-api"
environment_file = "/etc/ripuh/env/sportsfix-api.env"
keep_releases = 5

[health]
type = "http"
url = "http://127.0.0.1:7248/health"
timeout_seconds = 5
attempts = 10
delay_seconds = 2
```

On the VM:

```bash
ripuh add sportsfix-api --from ./sportsfix-api.toml
sudoedit /etc/ripuh/env/sportsfix-api.env
```

For ASP.NET, a typical local-only listener is:

```text
ASPNETCORE_ENVIRONMENT=Production
ASPNETCORE_URLS=http://127.0.0.1:7248
```

Application secrets remain host configuration and do not belong in release artifacts.

## 5. Build an application artifact

The upload filename is authoritative metadata:

```text
<app>_<release>_<runtime>.tar.gz
```

Example:

```text
sportsfix-api_2026-10-16_0861_linux-x64.tar.gz
```

The archive root must contain `artifact.json`:

```json
{
  "schema": 1,
  "application": "sportsfix-api",
  "version": "2026-10-16_0861",
  "createdUtc": "2026-10-16T14:21:00Z",
  "runtime": "linux-x64",
  "configuration": "Release",
  "gitCommit": "optional-git-sha"
}
```

The configured entrypoint must also exist in the archive and be executable.

A sibling `.sha256` file is optional for `ripuhdev upload`: when present it is verified; when absent, `ripuhdev` computes the checksum and creates the upload sidecar temporarily itself.

## 6. Upload and deploy

From the workstation:

```bash
ripuhdev upload sportsfix-prod \
  ./artifacts/sportsfix-api_2026-10-16_0861_linux-x64.tar.gz
```

That resolves the restricted deployment identity from the host profile and performs:

```text
artifact     -> /incoming/payloads/
checksum     -> /incoming/payloads/
ready marker -> /incoming/ready/       (LAST)
```

The ready marker activates `ripuh-updater.path`. The server then independently validates checksum, archive structure, manifest, application identity, release identity, runtime, entrypoint, and health policy before treating the deployment as successful.

No admin SSH credential or workstation sudo is involved in routine uploads.

## 7. Observe and rollback

On the VM:

```bash
ripuh sportsfix-api status
ripuh sportsfix-api releases
ripuh sportsfix-api logs --follow
ripuh updater status
```

Manual rollback:

```bash
ripuh sportsfix-api rollback
```

or:

```bash
ripuh sportsfix-api rollback 2026-10-16_0801
```

Activation failures automatically restore and health-check the previous release when one exists.

## 8. Add another developer/workstation

On the second workstation:

```bash
ripuhdev host add sportsfix-prod \
  --host 20.30.40.50 \
  --identity alice

ripuhdev identity create sportsfix-prod --identity alice
```

Then authorise that **public** key using one-time admin SSH access:

```bash
ripuhdev authorise sportsfix-prod \
  --identity alice \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

The second workstation can now run:

```bash
ripuhdev test sportsfix-prod --identity alice
ripuhdev upload sportsfix-prod ./artifact.tar.gz --identity alice
```

No private deployment key is shared between workstations.

To revoke remote access while retaining the local key:

```bash
ripuhdev unauthorise sportsfix-prod \
  --identity alice \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

To delete only the local keypair afterward:

```bash
ripuhdev identity remove sportsfix-prod --identity alice
```

## 9. Hooks and diagnostics

Hooks remain trusted server-side configuration:

```bash
ripuh hooks add ./notify-failure.sh \
  --event deploy.failed \
  --app sportsfix-api

ripuh hooks list
```

Uploaded artifacts cannot install hooks.

General diagnostics:

```bash
ripuh doctor
journalctl -u ripuh-updater.service
ripuh sportsfix-api logs --since 1h -n 200
```

## Current boundary

RIPUH 0.6.1 intentionally stops before the edge subsystem. Nginx routing is Milestone 7 and Certbot/ACME automation is Milestone 8. Cryptographic artifact signing is planned for 1.1 and is intentionally separate from SSH deploy-key authentication.
