# Host Bootstrap

ARCH_NODE:Host Bootstrap

Host bootstrap converts a supported Ubuntu machine into a reproducible RIPUH host. Installation is idempotent: it repairs managed files and upgrades binaries without deleting registered applications, releases, hooks, history, or secrets.

## Boundary

The shell `INSTALL` entrypoint only locates a distribution/development binary and invokes `sudo ripuh install`. Package/user/filesystem/SSH/systemd/sudo policy lives in Rust so there is one implementation to test and upgrade.

## Safety

RIPUH validates Ubuntu before mutation, validates sudoers through `visudo`, validates SSH configuration through `sshd -t`, never automatically reboots, and reports reboot-required state through doctor.

ARCH_REFERENCE:Automatic Ingress

Bootstrap creates the deploy/updater accounts, SFTP chroot, ingress directories, updater path/service units, and narrowly scoped updater sudo permissions.

ARCH_REFERENCE:RIPUH

Bootstrap installs the operator and privileged binaries into root-owned production paths and then uses `ripuh doctor` as the final consistency gate.

ARCH_REFERENCE:Developer Workstation

`ripuhdev init` is the normal remote caller of Host Bootstrap. It transports the server package and one public deployment key through ephemeral administrator SSH access, then verifies the restricted deployment connection after installation.

ARCH_REFERENCE:Deployment Identities

Bootstrap registers the initial named public deployment identity and migrates legacy flat authorized-key state during upgrades.
