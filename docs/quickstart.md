# RIPUH 0.6 Practical Quickstart

This guide is for a disposable Ubuntu VM. Milestones 7–8 (Nginx and automatic TLS) are intentionally not part of this snapshot yet.

## 1. Build a RIPUH host distribution

RIPUH 0.6 packages must currently be built on Linux for the machine architecture that will run them.

```bash
python3 scripts/package_release.py
```

The output contains:

```text
dist/
├── ripuh_0.6.0_linux-x64.tar.gz
└── ripuh_0.6.0_linux-x64.tar.gz.sha256
```

The archive contains `ripuh`, `ripuh-priv`, `INSTALL`, and `manifest.json`. A Rust toolchain is not required on the target VM.

## 2. Bootstrap a clean Ubuntu VM

Copy the RIPUH distribution and the public key that should be allowed to upload application artifacts:

```bash
scp dist/ripuh_0.6.0_linux-x64.tar.gz ~/.ssh/ripuh-deploy.pub admin@vm:/tmp/
ssh admin@vm
```

On the VM:

```bash
cd /tmp
tar -xzf ripuh_0.6.0_linux-x64.tar.gz
cd ripuh_0.6.0_linux-x64
./INSTALL --deploy-authorized-key /tmp/ripuh-deploy.pub
```

`INSTALL` escalates through `sudo` when run as a normal administrator and runs directly when already root. It:

- validates Ubuntu;
- runs `apt-get update` and, unless suppressed, `apt-get upgrade -y`;
- installs required host packages;
- installs `ripuh` and `ripuh-priv` into root-owned paths;
- creates `deploy` and `updater` system users;
- initializes `/etc/ripuh`, `/opt/ripuh/apps`, `/var/lib/ripuh`, and `/srv/ripuh`;
- installs the restricted SFTP policy;
- installs/activates `ripuh-updater.path`;
- validates sudoers and SSH configuration;
- runs `ripuh doctor` as the final gate;
- reports, but never performs, a required reboot.

For a host where OS packages are already managed separately:

```bash
./INSTALL --skip-system-upgrade --deploy-authorized-key /tmp/ripuh-deploy.pub
```

The installer is designed to be rerunnable. Existing application releases, hooks, history, and environment files are retained.

## 3. Register an application

A SportsFix-style application definition looks like:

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

Register it:

```bash
ripuh add sportsfix-api --from ./sportsfix-api.toml
```

RIPUH creates and enables the generated systemd unit, but the first artifact still needs to establish `current` before the service can successfully run.

Set host-specific configuration separately from releases:

```bash
sudoedit /etc/ripuh/env/sportsfix-api.env
```

For ASP.NET, a typical local-only listener includes:

```text
ASPNETCORE_ENVIRONMENT=Production
ASPNETCORE_URLS=http://127.0.0.1:7248
```

Application secrets remain host configuration and do not belong in artifacts.

## 4. Build an application artifact

The upload filename is authoritative metadata and must be:

```text
<app>_<release>_<runtime>.tar.gz
```

For example:

```text
sportsfix-api_2026-10-16_0801_linux-x64.tar.gz
```

The archive root must contain `artifact.json`:

```json
{
  "schema": 1,
  "application": "sportsfix-api",
  "version": "2026-10-16_0801",
  "createdUtc": "2026-10-16T13:21:00Z",
  "runtime": "linux-x64",
  "configuration": "Release",
  "gitCommit": "optional-git-sha"
}
```

The configured entrypoint must also exist in the archive and be executable. Generate a sibling checksum:

```bash
sha256sum sportsfix-api_2026-10-16_0801_linux-x64.tar.gz \
  > sportsfix-api_2026-10-16_0801_linux-x64.tar.gz.sha256
```

RIPUH rejects traversal, absolute paths, archive links, special files, duplicate members, oversized archives, wrong runtime/application/release metadata, and checksum mismatches before activation.

## 5. Upload through the restricted deploy account

The helper script verifies the local checksum, uploads the archive and checksum first, and uploads the `.ready` marker last:

```bash
python3 scripts/upload_artifact.py \
  --host vm.example.com \
  --identity ~/.ssh/ripuh-deploy \
  --artifact ./artifacts/sportsfix-api_2026-10-16_0801_linux-x64.tar.gz
```

Or select the newest artifact in a directory:

```bash
python3 scripts/upload_artifact.py \
  --host vm.example.com \
  --identity ~/.ssh/ripuh-deploy \
  --latest ./artifacts
```

The `deploy` account is SFTP-only, chrooted, cannot obtain a shell, and cannot control systemd or modify RIPUH configuration. Modern OpenSSH `scp` uses SFTP by default; do not force legacy SCP protocol.

Server-side flow:

```text
archive + checksum
        ↓
/incoming/payloads
        ↓
.ready uploaded last
        ↓
ripuh-updater.path
        ↓
ripuh-updater.service
        ↓
validated root-owned staging copy
        ↓
immutable release
        ↓
atomic current switch
        ↓
systemd restart
        ↓
health check
   ┌────┴────┐
 success   failure
            ↓
         rollback
```

Rejected uploads are moved under `/srv/ripuh/quarantine/` with `rejection.json`.

## 6. Operate the application

```bash
ripuh list
ripuh sportsfix-api status
ripuh sportsfix-api health
ripuh sportsfix-api releases
ripuh sportsfix-api logs --follow
ripuh sportsfix-api restart
```

Manual rollback:

```bash
ripuh sportsfix-api rollback
ripuh sportsfix-api rollback 2026-10-16_0700
```

A rollback target is health checked. If it fails, RIPUH attempts to restore and verify the release that was current before the rollback request.

Inspect ingress/quarantine counts:

```bash
ripuh updater status
```

Ingress directories deliberately remain private; this read-only command therefore crosses the constrained privileged helper and may request sudo for an administrator.

## 7. Hooks

Hooks are installed by an administrator and copied into root-owned RIPUH storage:

```bash
ripuh hooks add ./notify-failure.sh \
  --event deploy.failed \
  --app sportsfix-api

ripuh hooks list
```

Uploaded application artifacts cannot register hooks. Hooks run as `updater`, are time-bounded, receive only the documented `RIPUH_*` context, and may call safe RIPUH service operations themselves. Nested updater processing from a hook is rejected to avoid lock recursion.

## 8. Diagnose the host

```bash
ripuh doctor
systemctl status ripuh-updater.path
journalctl -u ripuh-updater.service
```

Application logs remain standard journald logs:

```bash
ripuh sportsfix-api logs --since 1h -n 200
```

## Current boundary

RIPUH 0.6 intentionally stops before the edge subsystem. Nginx routing is Milestone 7 and Certbot/ACME automation is Milestone 8. Until then, configure any reverse proxy independently of RIPUH while testing application deployment.
