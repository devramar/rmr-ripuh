# Privileged Boundary — Linux

ARCH_NODE:Privileged Boundary

`ripuh-priv` and sudo execute semantic commands; installed sudo policy does not grant deploy account administration. `src/install/system_files.rs` renders policy. Sudo caching is OS policy, not RIPUH.

ARCH_REFERENCE:Application Management

Native privileged operations implement registered service changes.
