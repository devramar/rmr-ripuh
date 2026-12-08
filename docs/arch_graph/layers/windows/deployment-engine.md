# Deployment Engine — Windows

ARCH_NODE:Deployment Engine

`src/platform/windows/deployment.rs` uses private ticketed manual spool; shared engine validates Windows path rules and publishes under protected NTFS roots. Native version operations use broker. ACL/native acceptance pending.

ARCH_REFERENCE:Application Runtime

Native launch and supervision implement the runtime contract.
