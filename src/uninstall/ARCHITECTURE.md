# Distribution Lifecycle

ARCH_NODE:Distribution Lifecycle

Distribution Lifecycle defines how RIPUH and `ripuhdev` are packaged, installed, replaced and removed without confusing product-owned state with external operating-system packages.

## Server replacement

Plain `ripuh uninstall` removes the RIPUH operator/updater control plane while preserving registered application units, releases, configuration/state, operational optional-module state, and the restricted deploy-account SSH policy. This creates an explicit replacement window in which systemd applications continue running and uploads remain constrained/queueable while a new RIPUH release installs its preferred control-plane representation.

## Destructive purge

`ripuh uninstall --purge` is explicit host cleanup. It stops/removes managed application units and users and deletes RIPUH-owned configuration, release/state and ingress data. RIPUH-owned Nginx/Certbot integration is removed, but apt packages and general Certbot CA state are not blindly deleted because they may be shared with non-RIPUH workloads.

## Workstation lifecycle

`ripuhdev` is independently consumable. Its install/update scripts place the client in a user-local PATH; normal uninstall preserves profiles/private deployment identities and `--purge` deletes them explicitly.

ARCH_REFERENCE:Application Management

Replacement-safe server removal leaves systemd-owned application processes/configuration intact; destructive purge deliberately tears those managed workloads down.

ARCH_REFERENCE:Edge Delivery

Purge removes RIPUH-owned route/proxy/renewal integration while avoiding ownership claims over external package installation or shared certificate state.

ARCH_REFERENCE:Developer Workstation

The workstation client has a separate distribution surface and user-local lifecycle so using `ripuhdev` never requires installing server components.

ARCH_REFERENCE:Host Bootstrap

A new server package can run Host Bootstrap after plain uninstall to reconstruct the control plane around preserved application/module state.
