# Edge administration

The native `ripuh edge` and workstation `ripuhdev <server> edge` namespaces expose the same routing operations. Remote edge administration uses the configured administrator SSH identity (never the restricted deployment identity). Use the updated binaries on both ends. Existing native aliases `edge routes`, `install edge`, `install nginx` and `install auto-tls --email` remain accepted.

## Commands

The following examples use the workstation prefix; replace `ripuhdev my-server` with `ripuh` in a host shell. Native installation requires `sudo`; the remote installer elevates through the existing typed transport.

```sh
ripuhdev my-server edge status
# Unplug a selected provider before installing another:
ripuhdev my-server edge uninstall
ripuhdev my-server edge install nginx
ripuhdev my-server edge install nginx --tls-email ops@example.com
ripuhdev my-server edge route list
ripuhdev my-server edge route add api.example.com --app my-api --upstream http://127.0.0.1:8080
ripuhdev my-server edge route show api.example.com
ripuhdev my-server edge route edit api.example.com --app my-api --upstream http://127.0.0.1:8081
ripuhdev my-server edge test
ripuhdev my-server edge reload
ripuhdev my-server edge route remove api.example.com
```

`--tls-email` enables the optional Certbot module (installing Nginx first if necessary); it does not issue a certificate for every route. The existing `--tls none` default means HTTP without local certificate management; `--tls auto` requests certificate issuance for that route. After installing the auto-TLS module and arranging public DNS and HTTP-01 reachability, `edge tls issue <hostname>` and `edge tls renew [--dry-run]` retain their existing semantics. `edge route edit` retains the native replacement/upsert behavior. Routes and certificate operations are validated on the host, including registered application checks and provider capabilities.

## Transport and permissions

`status`, `route list`/`routes` and `route show` are read-only and do not request sudo. Install, uninstall, add/edit/remove, test, reload and TLS operations use the same administrator SSH/sudo preflight as application management. Interactive operations can prompt for SSH/sudo credentials; noninteractive elevation uses `sudo -n` and fails if unavailable. All remote commands stream output and preserve the existing transport/elevation/error status conventions. Each leaf command accepts the usual admin credential override flags. Use `ripuhdev my-server edge --help` or a deeper `--help` without a configured host.

E1d adds `edge install cloudflare --credentials <local-json>` on both CLIs. The workstation sends the bounded credential through administrator SSH stdin into private temporary staging; native import copies it into protected host state. See [Cloudflare installation](edge-cloudflare.md). The E1d extension adds explicit unplug/reinstall switching and generated Cloudflare routes; provider-specific logs and Windows remote administration remain outstanding. Windows remote transport follows W6; provider integration follows W8.

## Optional native checkpoint

On a disposable Ubuntu host with Nginx already working, update the workstation and server binaries, compare remote and native `edge status`/`edge route list`, then use the remote CLI to create, inspect, test, reload and remove a temporary HTTP route. Use a loopback-bound test service and `curl --resolve` from the host to verify routing without external DNS. Confirm invalid upstreams are rejected and unrelated routes remain intact. Avoid requesting certificates for reserved `.test` names.

See [provider selection](edge-provider-selection.md) for migration and installation constraints.
