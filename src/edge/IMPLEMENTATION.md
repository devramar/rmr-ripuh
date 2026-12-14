# Edge Delivery

ARCH_NODE:Edge Delivery

`src/edge/{model,registry,manager,provider}.rs` — validated routes, desired state, serialized transactions and provider dispatch. `selection.rs` resolves the versioned host selection and validates legacy markers; `nginx_provider.rs` owns native activation and restoration; `nginx.rs` renders Nginx configuration; `install.rs` and `module_state.rs` own module installation and migration. `src/cli/mod.rs` — native edge commands; `cloudflare.rs` owns credential validation, package installation, the native connector service and deny-by-default configuration; `src/dev/{admin,manager}.rs` and `src/bin/ripuhdev.rs` — typed remote edge administration and private credential transport. Tests: milestone 7/8, E1a–E1d.

The host selects one provider in `edge/provider.toml`. Absent selection means legacy Nginx if its marker exists, otherwise None. Privileged installation persists that inference without modifying routes. Nginx/Certbot implements routing; Cloudflare implements native installation, status and connector restart with only a catch-all 404 until E1e. Caddy remains unsupported. The edge lock serializes RIPUH manager mutations and module installation, not independent Certbot jobs or external edits.
