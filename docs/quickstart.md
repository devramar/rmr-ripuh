# RIPUH 1.0 quickstart — W4.2c transition

This guide describes the implemented CLI routing, not the final W4.2 workflow. The guided password-first Ubuntu bootstrap is implemented in W4.2c; remote service administration, ordinary archive/stdin preparation and version management are pending. W4.1 server-side HTTP checks still exist until W4.2e; they are optional and not part of the target experience.

Append `--help` at any command level for contextual guidance.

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

For a new Ubuntu host with SSH password access, use `ripuhdev util bootstrap` and follow the prompts (local distribution required). For an existing authorised administrator key, use explicit flags:

Minimal host:

```bash
ripuhdev util bootstrap my-server \
  --host 192.0.2.10 \
  --identity dev-pc \
  --admin-user admin \
  --admin-identity ~/.ssh/azure-admin.pem \
  --server-package ./dist/ripuh/latest/linux-x64/ripuh_latest_linux-x64.tar.gz
```

Interactive terminals are offered optional Nginx and automatic-TLS setup. For deterministic automation:

```bash
ripuhdev util bootstrap my-server \
  --host 192.0.2.10 \
  --identity dev-pc \
  --admin-user admin \
  --admin-identity ~/.ssh/azure-admin.pem \
  --nginx \
  --auto-tls \
  --tls-email ops@example.com \
  --non-interactive
```

`--auto-tls` implies Nginx.

The explicit bootstrap path creates a user-only local deployment key, uploads only its public half plus the server package through the resolved administrator connection, executes the remote `INSTALL`, removes bootstrap files, and verifies restricted deployment access.

## 3. Verify host/bootstrap state

On the VM:

```bash
ripuh doctor
ripuh deploy-keys list
systemctl status ripuh-updater.path
```

From the workstation:

```bash
ripuhdev my-server identity test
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
name = "my-api"
description = "Example public API"
install_root = "/opt/ripuh/apps/my-api"
entrypoint = "MyApi"
service_user = "ripuh-my-api"
environment_file = "/etc/ripuh/env/my-api.env"
keep_releases = 5

```

On the VM:

```bash
ripuh add my-api --from ./my-api.toml
sudoedit /etc/ripuh/env/my-api.env
```

Typical ASP.NET listener configuration:

```text
ASPNETCORE_ENVIRONMENT=Production
ASPNETCORE_URLS=http://127.0.0.1:7248
```

Keep secrets/environment configuration outside release artifacts.

## 5. Build an application artifact

Package the application executable and its assets at the archive root. The configured entrypoint must exist and be executable. Do not include secrets or operator environment configuration.

```bash
tar -C ./build-output -czf ./my-api.tar.gz .
```

RIPUH prepares its canonical manifest and filename automatically. See [artifact preparation](artifact-preparation.md) for metadata, limits and compatibility with prebuilt canonical archives.

## 6. Upload and deploy

```bash
ripuhdev my-server my-api upload ./my-api.tar.gz --version 1.0.0
```

Or stream a gzip tar without a separate build archive:

```bash
set -o pipefail
tar -C ./build-output -czf - . |
  ripuhdev my-server my-api upload - --version 1.0.1
```

Older host profiles without a cached runtime can use `--runtime linux-x64`. No administrator authentication is needed for upload. The upload result confirms ingress, not server deployment success.

The client sends:

```text
artifact     -> /incoming/payloads/
checksum     -> /incoming/payloads/
ready marker -> /incoming/ready/       LAST
```

The ready marker activates `ripuh-updater.path`. The server independently validates the upload, installs an immutable release, atomically replaces `active-release`, restarts the app, runs trusted hooks, and automatically rolls back on transaction failure when a previous release exists. Application correctness is operator-owned.

## 7. Expose through Nginx

With the Nginx module installed:

```bash
ripuh edge route add api.sportsfix.co \
  --app my-api \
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
  --app my-api \
  --upstream http://127.0.0.1:7248 \
  --tls auto
```

or edit an existing HTTP route:

```bash
ripuh edge route edit api.sportsfix.co \
  --app my-api \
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
ripuh my-api status
ripuh my-api releases
ripuh my-api logs --follow
ripuh updater status
```

Manual rollback:

```bash
ripuh my-api rollback
```

or:

```bash
ripuh my-api rollback 2026-10-16_0801
```

## 10. Add another workstation

On the second workstation:

```bash
ripuhdev servers add my-server \
  --host 192.0.2.10 \
  --identity alice

ripuhdev my-server identity create --identity alice
```

Authorise only its public key using one-time admin access:

```bash
ripuhdev my-server identity authorise \
  --identity alice \
  --admin-user admin \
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

## CLI migration from W4.1

| Former command | W4.2a command |
|---|---|
| `ripuhdev init <profile> ...` | `ripuhdev util bootstrap <profile> ...` |
| `ripuhdev hosts` | `ripuhdev servers list` |
| `ripuhdev host add/remove <profile>` | `ripuhdev servers add/remove <profile>` |
| `ripuhdev host show <profile>` | `ripuhdev <profile> status` |
| `ripuhdev host probe <profile>` | `ripuhdev <profile> status --probe` |
| `ripuhdev identity create/list/remove <profile>` | `ripuhdev <profile> identity create/list/remove` |
| `ripuhdev authorise/unauthorise/test <profile>` | `ripuhdev <profile> identity authorise/unauthorise/test` |
| `ripuhdev upload <profile> <artifact>` | `ripuhdev <profile> <app> upload <artifact>` |

Existing profile files and deployment keys remain readable; no automatic schema migration or key regeneration. Reserved server names (case-insensitive): `util`, `servers`, `help`. Reserved application names: `status`, `doctor`, `credentials`, `identity`, `service`, `help`. For a conflicting existing server profile, create a new non-reserved profile pointing to the same endpoint with a **new unique deployment identity**, create and authorise that identity, test it, then revoke the old identity on the server if no longer needed. Remove the old profile only when ready (`servers remove`, without `--purge-keys` to retain keys). Existing applications with conflicting names remain accessible through the server-side `ripuh` CLI; plan a separate application migration before changing an installed application's identity or persistent data. No automatic renaming or deletion is performed.

## Target W4.2 workflow (version commands pending)

```bash
ripuhdev util bootstrap
ripuhdev my-server service create my-api
ripuhdev my-server my-api upload ./my-api.tar.gz --version 1.0.0
ripuhdev my-server my-api status
ripuhdev my-server my-api version list
ripuhdev my-server my-api version set 1.0.0 --restart-now
```

Bootstrap, service creation, transparent uploads and status are implemented. Version selection and execution history remain later W4.2 milestones.
