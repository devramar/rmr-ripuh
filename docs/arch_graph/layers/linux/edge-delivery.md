# Edge Delivery — Linux

ARCH_NODE:Edge Delivery

`src/edge/` resolves one selected edge provider (currently None or Nginx), generates Nginx config and manages optional Certbot webroot/TLS renewal. Existing module markers migrate without changing routes. External DNS and network access are operator prerequisites.

ARCH_REFERENCE:Host Bootstrap

Optional routing depends on host module provisioning.
