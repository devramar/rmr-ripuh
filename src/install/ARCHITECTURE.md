# Host Bootstrap

ARCH_NODE:Host Bootstrap

Host Bootstrap converts a supported Ubuntu machine into a reproducible RIPUH host. Installation is idempotent: it repairs managed core files and upgrades binaries without deleting registered applications, releases, hooks, history, secrets, or optional-module state.

## Boundary

The shell `INSTALL` entrypoint only locates a distribution/development binary and invokes `sudo ripuh install`. Package/user/filesystem/SSH/systemd/sudo policy lives in Rust so there is one implementation to test and upgrade.

The core host remains minimal. Nginx and automatic TLS are explicit optional modules that may be requested during bootstrap or installed later with `ripuh install <module>`.

## Safety

RIPUH validates Ubuntu before mutation, validates sudoers through `visudo`, validates SSH through `sshd -t`, never automatically reboots, and reports reboot-required state through doctor. Optional Nginx activation validates generated config before reload/start.

ARCH_REFERENCE:Automatic Ingress

Bootstrap creates the deploy/updater accounts, SFTP chroot, ingress directories, updater path/service units, and narrowly scoped updater sudo permissions.

ARCH_REFERENCE:RIPUH

Bootstrap installs operator/privileged binaries into root-owned production paths and uses `ripuh doctor` as the final core/module consistency gate.

ARCH_REFERENCE:Developer Workstation

`ripuhdev util bootstrap` is the normal remote caller, transporting the server package and one public deployment key through ephemeral administrator SSH access and selecting optional modules when requested.

ARCH_REFERENCE:Deployment Identities

Bootstrap registers the initial named public deployment identity and migrates legacy flat authorized-key state during upgrades.

ARCH_REFERENCE:Edge Delivery

Bootstrap delegates optional Nginx/Certbot setup to Edge Delivery rather than making those packages core host prerequisites.

ARCH_REFERENCE:Distribution Lifecycle

After replacement-safe uninstall, a newer package runs Host Bootstrap to reconstruct the control plane around preserved app/module state.
