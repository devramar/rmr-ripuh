# Edge Delivery — Linux

ARCH_NODE:Edge Delivery

`src/edge/` resolves one selected provider. Nginx generates proxy configuration and optional Certbot webroot/TLS renewal. Cloudflare installation uses signed apt packages and a RIPUH-owned systemd dynamic identity with a private runtime copy of its tunnel credential; Generated ingress ends with a catch-all 404. Unplug removes only owned integration and preserves desired routes. Existing module markers migrate without changing routes. External DNS and network access are operator prerequisites.

ARCH_REFERENCE:Host Bootstrap

Optional routing depends on host module provisioning.

Read-only diagnostics compare the generated ingress and unit to desired state and inspect credential metadata. Application unregister holds the edge lock and refuses references in active or dormant routes. Full purge uses the same ownership-checked unplug.
