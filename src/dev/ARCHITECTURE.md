# Developer Workstation

ARCH_NODE:Developer Workstation

`ripuhdev` owns the relationship between one workstation/CI environment and one or more RIPUH hosts. It stores host profiles and restricted deployment private keys locally, but never stores privileged VM administrator credentials.

Administrator SSH access is deliberately ephemeral: `init`, `authorise`, and `unauthorise` accept an existing SSH user/key/config alias for that invocation only. Routine uploads use the low-privilege `deploy` account.

## Trust establishment

A local deployment identity is an independent SSH keypair. Its private key remains beneath the current user's RIPUH configuration root; only the public half is registered on the VM. Multiple developers authorise separate keys rather than copying one private deployment key between machines.

`ripuhdev init` combines local identity creation, one-time admin transport, server-package upload, remote `INSTALL`, optional edge-module selection, and a final restricted-SFTP connection test. Interactive use may prompt for Nginx/automatic TLS; automation uses explicit flags.

## Routine deployment

`ripuhdev upload` resolves host, port, deploy user and private identity from the profile. It uploads artifact/checksum before the `.ready` marker, preserving the server updater's completion boundary.

## Local product lifecycle

`ripuhdev` is installed independently from the VM product. Source/package scripts target a user-owned binary path; normal removal preserves connection profiles and private deployment identities, while explicit purge deletes that local trust material.

ARCH_REFERENCE:Automatic Ingress

Developer Workstation speaks the ready-marker protocol owned by Automatic Ingress; it never bypasses server-side artifact validation.

ARCH_REFERENCE:Host Bootstrap

Developer Workstation invokes Host Bootstrap over one-time administrator SSH access and may request optional modules, then stops depending on that privileged credential.

ARCH_REFERENCE:Deployment Identities

Developer Workstation owns private key material while the host-side registry owns only named public keys.

ARCH_REFERENCE:Edge Delivery

During bootstrap the workstation may request Nginx/automatic TLS installation, but public route/certificate state remains owned and validated on the VM.

ARCH_REFERENCE:Distribution Lifecycle

Developer Workstation consumes the independent `dist/ripuhdev` product and user-local install/update/uninstall flow.
