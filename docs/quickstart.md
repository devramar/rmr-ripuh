# RIPUH 1.0 quickstart

This walkthrough covers the practical Linux path from a source checkout to a deployed ASP.NET application exposed through optional Nginx/TLS.

## 1. Build and verify

```bash
cargo build --all-targets
cargo test --all-targets
python3 scripts/package_release.py
```

The package builder creates independent server/client surfaces below `dist/ripuh/` and `dist/ripuhdev/`. Use `--product ripuh` or `--product ripuhdev` when only one distribution is needed.

For source-built workstation use, install `ripuhdev` onto your user PATH:

```bash
./scripts/install
```

Later:

```bash
./scripts/update
./scripts/uninstall          # preserve profiles/keys
./scripts/uninstall --purge  # also delete profiles/private deploy identities
```

## 2. Bootstrap the VM

Minimal host:

```bash
ripuhdev init sportsfix-prod \
  --host 20.30.40.50 \
  --identity devramar \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

Interactive terminals are offered optional Nginx and automatic-TLS setup. For deterministic automation:

```bash
ripuhdev init sportsfix-prod \
  --host 20.30.40.50 \
  --identity devramar \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem \
  --nginx \
  --auto-tls \
  --tls-email ops@example.com \
  --non-interactive
```

`--auto-tls` implies Nginx.

The init path creates a user-only local deployment key, uploads only its public half plus the server package through the supplied one-time admin connection, executes the remote `INSTALL`, removes bootstrap files, and verifies restricted deployment access.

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

If edge modules were not selected during bootstrap, they can be added independently:

```bash
sudo ripuh install nginx
sudo ripuh install auto-tls --email ops@example.com
```

## 4. Register an application

Example application definition:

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

Typical ASP.NET listener configuration:

```text
ASPNETCORE_ENVIRONMENT=Production
ASPNETCORE_URLS=http://127.0.0.1:7248
```

Keep secrets/environment configuration outside release artifacts.

## 5. Build an application artifact

The upload filename is authoritative metadata:

```text
<app>_<release>_<runtime>.tar.gz
```

Example:

```text
sportsfix-api_2026-10-16_0861_linux-x64.tar.gz
```

The archive root contains `artifact.json`:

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

The configured entrypoint must exist and be executable. A sibling `.sha256` is optional for `ripuhdev upload`; the client verifies it when present or computes temporary sidecar data itself.

## 6. Upload and deploy

```bash
ripuhdev upload sportsfix-prod \
  ./artifacts/sportsfix-api_2026-10-16_0861_linux-x64.tar.gz
```

The client sends:

```text
artifact     -> /incoming/payloads/
checksum     -> /incoming/payloads/
ready marker -> /incoming/ready/       LAST
```

The ready marker activates `ripuh-updater.path`. The server independently validates the upload, installs an immutable release, atomically replaces `active-release`, restarts the app, runs hooks/health checks, and automatically rolls back on failure when a healthy previous release exists.

## 7. Expose through Nginx

With the Nginx module installed:

```bash
ripuh edge route add api.sportsfix.co \
  --app sportsfix-api \
  --upstream http://127.0.0.1:7248
```

RIPUH only accepts loopback HTTP upstreams, keeping the app itself off the public interface.

Check:

```bash
ripuh edge status
ripuh edge routes
ripuh edge test
```

RIPUH owns `/etc/nginx/conf.d/ripuh.conf`; do not manually edit it.

## 8. Enable automatic TLS

Before requesting a certificate:

1. point the hostname's DNS A/AAAA records at the VM;
2. allow inbound TCP 80 and 443 through the cloud/network firewall;
3. ensure `sudo ripuh install auto-tls --email ...` has been completed.

Then either create the route directly with TLS:

```bash
ripuh edge route add api.sportsfix.co \
  --app sportsfix-api \
  --upstream http://127.0.0.1:7248 \
  --tls auto
```

or edit an existing HTTP route:

```bash
ripuh edge route edit api.sportsfix.co \
  --app sportsfix-api \
  --upstream http://127.0.0.1:7248 \
  --tls auto
```

RIPUH first keeps the HTTP ACME webroot reachable, asks Certbot for the certificate, then regenerates Nginx to add `:443` and redirect normal port-80 traffic to HTTPS. Certificate files are referenced through Certbot's stable `/etc/letsencrypt/live/<host>/` paths.

Renewal diagnostics:

```bash
ripuh edge tls renew --dry-run
systemctl status ripuh-certbot-renew.timer
```

## 9. Observe and rollback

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

## 10. Add another workstation

On the second workstation:

```bash
ripuhdev host add sportsfix-prod \
  --host 20.30.40.50 \
  --identity alice

ripuhdev identity create sportsfix-prod --identity alice
```

Authorise only its public key using one-time admin access:

```bash
ripuhdev authorise sportsfix-prod \
  --identity alice \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

No deployment private key is shared between workstations.

## 11. Replace or remove RIPUH

For a control-plane replacement/upgrade:

```bash
sudo ripuh uninstall
```

This removes RIPUH's operator/updater control plane but preserves app units, app/release/config/state data, optional-module state, and the restricted deploy-account SSH policy. Uploads can queue while the updater is absent. Extract the new server package and run its `./INSTALL` afterward.

For a destructive host cleanup:

```bash
sudo ripuh uninstall --purge
```

This removes RIPUH-managed workloads and state. Nginx and Certbot packages are left installed because they may be shared system packages; RIPUH-owned configuration/integration is removed.

## Current boundary

RIPUH 1.0 includes the hardened deployment, workstation, Nginx, automatic-TLS, distribution, and release-gate flows described above. Cryptographic artifact signing remains planned for 1.1 and is intentionally independent from SSH deployment-key authentication.
