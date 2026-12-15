# Edge Delivery

ARCH_NODE:Edge Delivery

`src/edge/{model,registry,manager,provider}.rs` — validated routes, desired state, serialized transactions and provider dispatch. `selection.rs` resolves the versioned host selection and validates legacy markers; `nginx_provider.rs` owns native activation and restoration; `nginx.rs` renders Nginx configuration; `install.rs` and `module_state.rs` own module installation and migration. `src/cli/mod.rs` — native edge commands; `cloudflare.rs` owns credential validation, package installation, the native connector service and transactional ingress generation; `detach.rs` owns explicit provider unplug without removing desired routes; `src/dev/{admin,manager}.rs` and `src/bin/ripuhdev.rs` — typed remote edge administration and private credential transport. Tests: milestone 7/8, E1a–E1f.

The host selects one provider in `edge/provider.toml`. Absent selection means legacy Nginx if its marker exists, otherwise None. Privileged installation persists that inference without modifying routes. Nginx/Certbot implements routing; Cloudflare implements native installation, status, generated ingress and transactional connector restart. An explicit detach marker authorises automatic restoration of saved routes. Caddy remains unsupported. The edge lock serializes RIPUH manager mutations and module installation, not independent Certbot jobs or external edits.

E1e: shared route mutation recovery reports both the original activation failure and any registry/provider restoration failure. A failed registry restoration prevents reapplying inconsistent desired state. The provider-native recovery remains provider-specific; this is not an atomic transaction across external services.

E1f: `cloudflare.rs` compares generated configuration, service unit and credential ownership/modes during read-only diagnostics; only root reads the credential itself in production. `src/privilege/operations.rs` holds the edge lock while guarding application removal against saved routes. `src/uninstall/mod.rs` invokes the shared owned unplug before full purge.
