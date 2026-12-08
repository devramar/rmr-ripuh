# Distribution Lifecycle

ARCH_NODE:Distribution Lifecycle

Server and workstation are independently distributed. Replacement-safe removal preserves workloads and configuration; explicit purge is destructive. Workstation normal uninstall preserves profiles and keys. Release gates are distinct from feature implementation.

ARCH_REFERENCE:Host Bootstrap

Reinstalls the control plane around preserved state.

ARCH_REFERENCE:Application Management

Keeps workloads during replacement and removes them only on explicit purge.
