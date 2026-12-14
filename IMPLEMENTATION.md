# RIPUH

ARCH_NODE:RIPUH

`src/main.rs`, `src/cli/mod.rs` (host CLI); `src/bin/ripuhdev.rs` (workstation CLI); `src/bin/ripuh-host.rs` (launcher/broker); `src/bin/ripuh-priv.rs` (Linux helper); `src/lib.rs` (shared domain). Start with the subsystem maps linked below.

## Subsystems

- [Privileged Boundary](src/privilege/IMPLEMENTATION.md)
- [Distribution Lifecycle](src/uninstall/IMPLEMENTATION.md)
- [Application Management](src/app/IMPLEMENTATION.md)
- [Deployment Identities](src/deploy_keys/IMPLEMENTATION.md)
- [Automatic Ingress](src/updater/IMPLEMENTATION.md)
- [Host Bootstrap](src/install/IMPLEMENTATION.md)
- [Deployment Engine](src/deployment/IMPLEMENTATION.md)
- [Edge Delivery](src/edge/IMPLEMENTATION.md)
- [Platform Integration](src/platform/IMPLEMENTATION.md)
- [Trusted Hooks](src/hooks/IMPLEMENTATION.md)
- [Developer Workstation](src/dev/IMPLEMENTATION.md)
- [Application Runtime](src/app/runtime/IMPLEMENTATION.md)


ARCH_REFERENCE:Developer Workstation

Exposes bootstrap, administration and restricted deployment from a workstation.

ARCH_REFERENCE:Application Management

Registers and operates native workloads.

ARCH_REFERENCE:Deployment Engine

Publishes and activates immutable releases.

ARCH_REFERENCE:Host Bootstrap

Creates and repairs the host control plane.

ARCH_REFERENCE:Platform Integration

Delegates native operations to the operating system.

ARCH_REFERENCE:Distribution Lifecycle

Separates workstation and server installation lifecycles.

ARCH_REFERENCE:Edge Delivery

Optionally exposes loopback HTTP applications.

ARCH_REFERENCE:Privileged Boundary

Administrative entry points delegate constrained mutations to the native privileged executor.

ARCH_REFERENCE:Deployment Identities

Workstation identity operations register or revoke restricted upload credentials.

ARCH_REFERENCE:Automatic Ingress

The updater consumes ready artifacts independently of workstation administration.

ARCH_REFERENCE:Trusted Hooks

Deployment and lifecycle entry points invoke administrator-owned hooks at defined phases.

ARCH_REFERENCE:Application Runtime

The host launcher resolves the selected release under its dedicated application identity.
