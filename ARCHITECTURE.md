# RIPUH

ARCH_NODE:RIPUH

RIPUH is a small-host deployment supervisor. It owns application registration, immutable release activation, deployment safety, trusted lifecycle extension, restricted artifact ingress, optional edge delivery, and host bootstrap while delegating long-running process supervision and networking primitives to standard operating-system components.

## Boundary

RIPUH deliberately does not become an init system, shell automation framework, container runtime, secrets manager, DNS provider, certificate authority, or workstation credential broker. Privileged host mutation is constrained through `ripuh-priv`; process lifecycle remains owned by systemd; public HTTP/TLS is delegated to Nginx; ACME certificate state is delegated to Certbot.

The product is split into server-side (`ripuh`, `ripuh-priv`) and workstation-side (`ripuhdev`) components. This keeps private developer deployment keys off managed VMs and keeps administrator SSH credentials out of persistent workstation profiles.

## Data flow

Routine deployment begins in `ripuhdev`, crosses OpenSSH using a restricted deployment identity, lands in server ingress, and is activated only after server-side validation by the automatic updater. Applications bind to loopback; when enabled, Edge Delivery maps validated public hostnames to those local services and optionally provisions TLS.

ARCH_REFERENCE:Developer Workstation

`ripuhdev` establishes host trust, owns workstation profiles/private deploy keys, implements routine artifact upload, and can request optional host modules during bootstrap.

ARCH_REFERENCE:Deployment Identities

RIPUH stores named deployment public keys and renders restricted OpenSSH authorization state; private halves never live on the VM.

ARCH_REFERENCE:Application Management

RIPUH registers applications and presents lifecycle/release state through a validated domain model and per-app Unix identity.

ARCH_REFERENCE:Privileged Boundary

Root-only host mutation crosses a semantic helper boundary that re-derives trusted service/path identity rather than accepting arbitrary commands from callers.

ARCH_REFERENCE:Platform Integration

Ubuntu/systemd integrations remain explicit behind small capability seams so future platform work can replace host behavior without rewriting deployment domain logic.

ARCH_REFERENCE:Deployment Engine

Validated artifacts flow through staging, immutable release installation, atomic activation, hooks, health and rollback.

ARCH_REFERENCE:Trusted Hooks

RIPUH publishes bounded lifecycle events to administrator-installed hooks without allowing uploaded artifacts to define executable behavior.

ARCH_REFERENCE:Automatic Ingress

Completed uploads use a ready-marker protocol driven by systemd path activation.

ARCH_REFERENCE:Host Bootstrap

RIPUH installs/repairs the Linux host primitives required by the deployment system and can opt into first-class modules.

ARCH_REFERENCE:Edge Delivery

Optional Nginx routing and Certbot-backed TLS expose loopback applications through transactional RIPUH-owned edge configuration without making either package a core requirement.

ARCH_REFERENCE:Distribution Lifecycle

Server and workstation products are independently packaged and installed; uninstall paths distinguish replacement-safe control-plane removal from destructive purge.
