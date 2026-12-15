# Host Bootstrap — Linux

ARCH_NODE:Host Bootstrap

`src/install/mod.rs` and `system_files.rs` provision and migrate managed units; `src/dev/bootstrap.rs` guides password-first Ubuntu connection.

ARCH_REFERENCE:Privileged Boundary

Host provisioning establishes the native authority boundary.

Bootstrap can select no edge, Nginx/Certbot or a locally managed Cloudflare connector. Tunnel credentials are imported via private SSH stdin.

ARCH_REFERENCE:Edge Delivery

Host installation selects optional edge modules without implicit switching.
