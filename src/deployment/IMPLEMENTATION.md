# Deployment Engine

ARCH_NODE:Deployment Engine

`src/deployment/artifact.rs` — canonical names/manifest, bounds, checksums, safe extraction; `engine.rs` — orchestration, activation/recovery and pruning; `activation.rs`, `release.rs` — marker and installed releases; `selection.rs` — pins and running-version report; `execution.rs` — native outcome summaries; `state.rs`, `history.rs` — transaction state/history. `windows_release.rs` is not declared in `deployment/mod.rs`; the shared `activation.rs` is authoritative. Tests: milestone 3, runtime W4.1, W4.2f–h.

ARCH_REFERENCE:Application Management

`engine.rs` resolves app configuration through `app/registry.rs`.

ARCH_REFERENCE:Trusted Hooks

`engine.rs` publishes gate and observer events through the injected dispatcher.
