# Application Runtime

ARCH_NODE:Application Runtime

`src/app/runtime.rs` resolves entrypoint and release; `src/bin/ripuh-host.rs` launches; `src/app/unit.rs` generates Linux lifecycle callbacks; `src/platform/windows/{host,process,profile}.rs` contain Windows child/identity handling. `src/deployment/execution.rs` stores Linux invocation bindings and completed summaries. `tests/runtime_w4_1.rs` and `tests/workstation_w4_2h.rs` cover contracts.

ARCH_REFERENCE:Deployment Engine

`app/runtime.rs` and `ripuh-host.rs` resolve activation and execution bindings from `deployment/`.
