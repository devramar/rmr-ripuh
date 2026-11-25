# RIPUH

ARCH_NODE:RIPUH

RIPUH is a small-host deployment supervisor. It owns application registration, immutable release activation, deployment safety, trusted lifecycle extension, restricted artifact ingress, optional edge delivery, and host bootstrap while delegating long-running process supervision and networking primitives to standard operating-system components.

## Boundary

RIPUH deliberately does not become an init system, shell automation framework, container runtime, secrets manager, DNS provider, certificate authority, or workstation credential broker. Host primitives remain platform-native: Linux uses systemd, `ripuh-priv`, Nginx and Certbot; the Windows roadmap maps the same product concepts to SCM, a `Ripuh.Host` broker, and Caddy rather than emulating Linux.

The product is split into server-side (`ripuh`, `ripuh-host`, and Linux `ripuh-priv`) and workstation-side (`ripuhdev`) components. This keeps private developer deployment keys off managed VMs and keeps administrator SSH credentials out of persistent workstation profiles.

## Data flow

Routine deployment begins in `ripuhdev`, crosses OpenSSH using a restricted deployment identity, lands in server ingress, and is activated only after server-side validation by the automatic updater. Applications bind to loopback; when enabled, Edge Delivery maps validated public hostnames to those local services and optionally provisions TLS.

ARCH_REFERENCE:Developer Workstation

`ripuhdev` establishes host trust, owns workstation profiles/private deploy keys, implements routine artifact upload, and can request optional host modules during bootstrap.

ARCH_REFERENCE:Deployment Identities

RIPUH stores named deployment public keys and renders restricted OpenSSH authorization state; private halves never live on the VM.

ARCH_REFERENCE:Application Management

RIPUH registers applications and presents lifecycle/release state through a validated domain model. Linux uses per-app Unix identities; Windows will use SCM service identities/service SIDs in W2.

ARCH_REFERENCE:Privileged Boundary

Privileged host mutation crosses a semantic boundary that re-derives trusted service/path identity rather than accepting arbitrary commands. Linux uses `ripuh-priv`; Windows introduces the local `Ripuh.Host` broker in W3.

ARCH_REFERENCE:Platform Integration

Linux and Windows integrations remain explicit behind small capability seams so platform-native behavior can evolve without rewriting deployment domain logic. W0/W1 establish Windows identity, paths, bootstrap, doctor and packaging before SCM lifecycle begins in W2.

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
