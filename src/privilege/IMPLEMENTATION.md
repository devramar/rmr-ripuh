# Privileged Boundary

ARCH_NODE:Privileged Boundary

`src/bin/ripuh-priv.rs`, `src/privilege/{client,operations}.rs` — Linux CLI/helper; `src/platform/windows/{broker,protocol,pipe,administration,deployment}.rs` — Windows local broker; `src/install/system_files.rs` — generated host policy. `src/dev/admin.rs` models remote admin commands, not the local privilege boundary.

ENV: the native editor captures an `EnvironmentSnapshot` through the constrained helper, and submits an `EnvironmentReplacement` via private stdin. Operations derive the registered path, validate ownership and mode, lock the app, compare the revision and atomically replace the environment. No additional updater sudo grants are introduced. Restart is a separate ordinary service operation after commit.
