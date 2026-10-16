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
