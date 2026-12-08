# Application Management

ARCH_NODE:Application Management

`src/app/config.rs` — validated app configuration/environment; `registry.rs` — authoritative definitions and template/validation; `manager.rs` — lifecycle facade; `unit.rs` — generated Linux service; `runtime.rs` — launch resolution. `src/cli/mod.rs` — native hierarchy/editor and command dispatch; `src/privilege/operations.rs` and Windows broker — trusted mutations.

ARCH_REFERENCE:Privileged Boundary

`cli/mod.rs` dispatches mutations through `privilege/client.rs` or the Windows broker.
