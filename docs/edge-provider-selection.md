# Edge provider selection

RIPUH can operate without public routing. A Linux host may select Nginx (with optional Certbot) or Cloudflare Tunnel (E1d connector installation; routing follows in E1e). Windows Caddy remains reserved. `ripuh edge status` displays the selected provider and its native installation/service state. No selected provider means edge activation and certificate operations are unavailable, even if unrelated Nginx software is installed on the host.

The trusted host configuration is `/etc/ripuh/edge/provider.toml`:

```toml
schema = 1
provider = "nginx"
```

Without that file, an existing valid `modules/nginx.toml` marker selects Nginx; otherwise the selection is `none`. Read-only commands never create or rewrite the file. Host installation/upgrade persists the inferred selection under the edge lock, without altering the route registry or reloading the existing service merely for migration. The legacy markers remain evidence of successful module installation. The `auto-tls` marker requires the Nginx marker; invalid or contradictory selection is an error, not a reason to fall back to another provider.

Use the native edge installation command to select Nginx on a host with no provider:

```sh
sudo ripuh edge install nginx
ripuh edge status
```

Reinstalling Nginx retains the same selection. Installing the optional auto-TLS module also requires or installs Nginx. Selection is published only after native installation succeeds, before the installed marker. An interrupted installation may require repair; native package/service installation is not a multi-file crash-atomic operation. A selected provider without its installation marker cannot activate routes. Retained routes with no selected provider need operator review before enabling public routing.

Provider switching is deliberately unavailable in E1d. Do not edit the selection file to switch providers: it neither removes the old provider nor installs the new one. Existing conflicting configuration, unknown schemas and unsupported platform/provider combinations are rejected before provider operations. Plain uninstall preserves selection and route state; purge retains its existing Nginx ownership boundaries and refuses unsupported selections.

See [edge implementation](../src/edge/IMPLEMENTATION.md) for source ownership. See [edge administration](edge-administration.md) for equivalent native and workstation commands. See [Cloudflare connector installation](edge-cloudflare.md) for package trust, credentials and native acceptance. Cloudflare purge remains blocked until E1f.
