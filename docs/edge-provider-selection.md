# Edge provider selection

RIPUH can operate without public routing. A Linux host may select Nginx (with optional Certbot) or Cloudflare Tunnel (locally managed). Windows Caddy remains reserved. `ripuh edge status` displays the selected provider and its native installation/service state. No selected provider means edge activation and certificate operations are unavailable, even if unrelated Nginx software is installed on the host.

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

Reinstalling Nginx retains the same selection. Installing the optional auto-TLS module also requires or installs Nginx. Selection reserves ownership before publishing provider configuration; the installed marker is written after native activation. An interrupted installation may require repair; native package/service installation is not a multi-file crash-atomic operation. A selected provider without its installation marker cannot activate routes. Unassigned routes on a never-configured host still require operator review. Explicitly unplugged routes may be restored automatically.

Use `sudo ripuh edge uninstall [nginx|cloudflare]` or `ripuhdev <server> edge uninstall [nginx|cloudflare]` to unplug the selected provider. A different named provider is rejected. The operation removes the selected provider's RIPUH-owned integration and credentials, preserves the desired route registry byte-for-byte, and selects `none`. Nginx's managed proxy configuration and Certbot integration are removed without uninstalling the apt packages or deleting certificates; the shared Nginx service is left running for unrelated sites. Cloudflare's dedicated service is stopped/disabled and its generated configuration and private tunnel credential removed. Keep an external copy of the tunnel credential. External DNS and Cloudflare account resources remain operator-owned.

An explicit detach marker distinguishes intentionally dormant routes from unexplained orphaned state. Routes can be added, edited and removed offline while detached; reinstallation validates all saved application references and generates the matching provider configuration. Nginx reattachment of `tls=auto` routes requires existing local certificate files and `--tls-email` if the Certbot module is absent. Cloudflare uses external TLS for both route modes. DNS changes are not automatic. An interrupted teardown/reattachment may require repair with the same provider; do not edit the selection file to switch. Plain RIPUH uninstall preserves provider state; full purge uses the owned unplug before deleting managed state. Saved route references block application removal even while detached.

See [edge implementation](../src/edge/IMPLEMENTATION.md) for source ownership. See [edge administration](edge-administration.md) for equivalent native and workstation commands. See [Cloudflare connector installation](edge-cloudflare.md) for package trust, credentials and native acceptance. See the Cloudflare guide for bootstrap flags and purge boundaries.
