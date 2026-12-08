# Operator quickstart (Ubuntu)

For machine setup only use `ripuhdev --quickstart` (paged in a terminal). This guide continues through first deployment. See [contributing](contributing.md) for building RIPUH itself. All examples use placeholder names and addresses.

## 1. Bootstrap

Prepare a reachable Ubuntu host with SSH and an administrative account, an installed workstation client and a compatible local server distribution. Run:

```sh
ripuhdev util bootstrap
```

Choose password, existing key or agent authentication; verify host trust, select local package, optionally generate/authorise a key, select optional modules and confirm. Stable/specific release downloads are unavailable. Opt into stored admin references to avoid repeated flags. A profile is registered after restricted SFTP verification; passwords and private-key contents are never stored in the profile.

```sh
ripuhdev servers list
ripuhdev my-server identity test
ripuhdev my-server doctor
```

For an existing authorised administrator key, automation can use:

```sh
ripuhdev util bootstrap my-server \
  --host 192.0.2.10 --identity dev-pc \
  --admin-user admin --admin-identity ~/.ssh/my-server-admin \
  --server-package ./ripuh_latest_linux-x64.tar.gz \
  --skip-system-upgrade --non-interactive
```

Use `--help` for current options. Existing profile references may supply admin credentials. Re-running explicit bootstrap with a compatible updated package is the current update route. See [remote administration](remote-administration.md).

## 2. Register a service

```sh
ripuhdev my-server service create my-api
```

Edit the generated TOML, choosing the actual relative entrypoint and retention. Optionally enter initial environment settings, review the transaction and confirm. Install any external runtime dependencies on the host first. For an HTTP app optionally bind to loopback, e.g. `ASPNETCORE_URLS=http://127.0.0.1:7248`. Do not put secrets in artifacts. `service add --from` is the file-based alternative; see [service management](service-management.md).

## 3. Upload an application build

Place the executable and assets in a build output directory; entrypoint must exist and be executable on Linux. No RIPUH manifest is needed:

```sh
tar -C ./build-output -czf ./my-api.tar.gz .
ripuhdev my-server my-api upload ./my-api.tar.gz --version 1.0.0
```

Or stream it:

```bash
set -o pipefail
tar -C ./build-output -czf - . |
  ripuhdev my-server my-api upload - --version 1.0.1
```

Old profiles may need `--runtime linux-x64` (use actual target). See [artifact preparation](artifact-preparation.md). Upload is asynchronous: the ready marker requests server deployment. Check status/logs; no application endpoint probes occur.

```sh
ripuhdev my-server my-api status
ripuhdev my-server my-api logs --follow
ripuhdev my-server my-api version list
ripuhdev my-server my-api version set 1.0.0 --restart-now
```

Without `--restart-now`, selection is deferred. Last completed outcome is independent of the currently running release. Application data persists; rollback does not reverse data migrations.

## 4. Extended administration and optional edge

```sh
ripuhdev my-server ssh
# Now on the host:
sudo -v
ripuh service list
ripuh my-api config show
ripuh my-api version list
```

Use native `ripuh` for host-only operations. Normal sudo caching applies within the shell; RIPUH does not change policy. See [native CLI](native-cli.md).

For public HTTP routing, install the optional module and register a loopback upstream:

```sh
sudo ripuh install edge
ripuh edge route add api.example.com --app my-api --upstream http://127.0.0.1:7248
ripuh edge test
```

For automatic TLS, point public DNS at the host and allow TCP 80/443, then:

```sh
sudo ripuh install auto-tls --email ops@example.com
ripuh edge route edit api.example.com --app my-api --upstream http://127.0.0.1:7248 --tls auto
ripuh edge tls renew --dry-run
```

RIPUH owns its generated Nginx configuration; Certbot uses webroot. DNS/firewalls and application monitoring are operator responsibilities.

## 5. Additional workstations and removal

Each workstation should use a distinct deployment identity. `ripuhdev servers add my-server --host 192.0.2.10 --identity second-pc`, then `ripuhdev my-server identity create --identity second-pc`, authorise using administrator access (`identity authorise`) and verify (`identity test`). Never share deployment private keys.

Normal `sudo ripuh uninstall` preserves managed workloads/state for replacement. `sudo ripuh uninstall --purge` is destructive; back up persistent data first. Workstation uninstall similarly preserves profiles and keys unless explicitly purged. See [release and maintenance](releasing.md).
