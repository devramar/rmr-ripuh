# Automatic Ingress — Linux

ARCH_NODE:Automatic Ingress

`src/updater/{ssh,systemd,processor}.rs` configure restricted OpenSSH SFTP and systemd.path activation; root snapshots untrusted ingress and quarantines failures.

ARCH_REFERENCE:Deployment Engine

The updater submits completed canonical archives to the shared deployment engine.
