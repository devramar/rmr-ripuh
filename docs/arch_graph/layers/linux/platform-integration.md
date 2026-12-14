# Platform Integration — Linux

ARCH_NODE:Platform Integration

`src/platform/service_manager.rs` wraps systemctl/journalctl; `user_manager.rs` owns Unix accounts; `package_manager.rs` uses apt. `src/config.rs` defines trusted paths.

ARCH_REFERENCE:Application Runtime

Native launch and supervision implement the runtime contract.
