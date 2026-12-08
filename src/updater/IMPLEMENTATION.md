# Automatic Ingress

ARCH_NODE:Automatic Ingress

`src/updater/processor.rs` — ready enumeration, safe copy, processing and quarantine; `ssh.rs` — chroot/SFTP policy; `systemd.rs` — native activation units; `src/util/secure_file.rs` — untrusted file opens. Tests: milestone 5, disposable Ubuntu acceptance.

ARCH_REFERENCE:Deployment Engine

`updater/processor.rs` hands root-controlled archive snapshots to `deployment/engine.rs`.
