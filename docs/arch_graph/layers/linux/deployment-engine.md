# Deployment Engine — Linux

ARCH_NODE:Deployment Engine

`src/deployment/engine.rs` stages beneath releases to avoid EXDEV across systemd sandbox mounts. `execution.rs` and `selection.rs` track native invocation/retention.

ARCH_REFERENCE:Application Runtime

Native launch and supervision implement the runtime contract.
