# Edge Delivery

ARCH_NODE:Edge Delivery

Edge Delivery is RIPUH's optional public HTTP/TLS layer. It translates validated public hostnames into Nginx routes targeting registered applications on loopback and can provision/renew ACME certificates through Certbot without allowing either tool to become the source of RIPUH routing truth.

## Optional boundary

A core RIPUH host does not require Nginx or Certbot. `ripuh install nginx` opts into routing; `ripuh install auto-tls` opts into certificate lifecycle and implies Nginx. Module state is explicit under trusted RIPUH configuration so doctor, uninstall and future upgrade logic can distinguish managed integrations from unrelated host packages.

## Routing invariant

Routes bind one validated DNS hostname to one registered application and a loopback-only `http://` upstream. Uploaded artifacts cannot create routes, choose public/internal arbitrary targets, or supply Nginx snippets.

RIPUH renders one generated Nginx configuration and treats route changes transactionally: persist candidate domain state, render, `nginx -t`, reload, and restore the prior route/config best-effort if activation fails.

## TLS invariant

Auto-TLS uses Certbot webroot/HTTP-01. RIPUH keeps `/.well-known/acme-challenge/` available on port 80, Certbot owns certificate material below `/etc/letsencrypt`, and generated Nginx references Certbot's stable live paths. RIPUH does not let Certbot edit its Nginx config.

ARCH_REFERENCE:Application Management

Edge Delivery verifies each route references a registered app and only exposes the app through its configured local listener rather than making the application process public-facing.

ARCH_REFERENCE:Privileged Boundary

Route mutation, Nginx activation and Certbot operations cross semantic `ripuh-priv` actions; unprivileged callers cannot submit arbitrary Nginx text or commands.

ARCH_REFERENCE:Host Bootstrap

Host Bootstrap installs optional edge packages/configuration when requested and records module state for later repair and diagnostics.

ARCH_REFERENCE:Distribution Lifecycle

Destructive RIPUH purge removes RIPUH-owned edge configuration/integration while deliberately leaving externally packaged Nginx, Certbot and CA storage available for other host workloads.

ARCH_REFERENCE:RIPUH

Edge Delivery remains an optional module beneath the core host supervisor rather than becoming a prerequisite for local-only/background applications.
