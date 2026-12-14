# Application Runtime — Linux

ARCH_NODE:Application Runtime

`src/app/unit.rs` generates dedicated account units with sandboxing. `src/bin/ripuh-host.rs` uses Unix exec; private home `/var/lib/ripuh/homes/<app>`. Root systemd callbacks bind invocation and report termination; live binding and completed history are separate.

ARCH_REFERENCE:Deployment Engine

The native launcher resolves the selected immutable release from shared activation state.
