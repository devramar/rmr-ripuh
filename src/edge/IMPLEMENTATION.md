# Edge Delivery

ARCH_NODE:Edge Delivery

`src/edge/{model,registry,manager,provider}.rs` — validated routes, desired state, serialized route transactions and provider contract. `nginx_provider.rs` owns native Nginx/Certbot activation and restoration; `nginx.rs` renders configuration; `install.rs` and `module_state.rs` own the existing optional module lifecycle. `src/cli/mod.rs` — edge commands. Tests: milestone 7/8 and E1a.

The default manager still selects Nginx. Installation markers, CLI status, diagnostics and uninstall remain legacy-compatible until later E1 units. The edge lock serializes RIPUH manager mutations and module installation, not independent Certbot jobs or external configuration edits.
