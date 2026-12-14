# Edge Delivery — Linux

ARCH_NODE:Edge Delivery

`src/edge/` resolves one selected provider. Nginx generates proxy configuration and optional Certbot webroot/TLS renewal. Cloudflare installation uses signed apt packages and a RIPUH-owned systemd dynamic identity with a private runtime copy of its tunnel credential; E1d starts with a catch-all 404. Existing module markers migrate without changing routes. External DNS and network access are operator prerequisites.

ARCH_REFERENCE:Host Bootstrap

Optional routing depends on host module provisioning.
