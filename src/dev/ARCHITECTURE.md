ARCH_NODE:Developer Workstation

## Boundary

`ripuhdev` owns the relationship between one workstation/CI environment and one or more RIPUH hosts. It stores host profiles and restricted deployment private keys locally, but never stores privileged VM administrator credentials.

Administrator SSH access is deliberately ephemeral: `init`, `authorise`, and `unauthorise` accept an existing SSH user/key/config alias for that invocation only. Routine uploads use the low-privilege `deploy` account.

## Trust establishment

A local deployment identity is an independent SSH keypair. Its private key remains beneath the current user's RIPUH configuration root; only the public half is registered on the VM. Multiple developers therefore authorise separate keys rather than copying one private deployment key between machines.

`ripuhdev init` combines local identity creation, one-time admin transport, server-package upload, remote `INSTALL`, and a final restricted-SFTP connection test.

## Routine deployment

`ripuhdev upload` resolves the host, port, deploy user, and private identity from the host profile. It uploads the artifact and SHA-256 checksum before the `.ready` marker, preserving the server updater's completion boundary.

ARCH_REFERENCE:Automatic Ingress

The workstation client speaks the ready-marker protocol owned by Automatic Ingress; it does not bypass or duplicate server-side artifact validation.

ARCH_REFERENCE:Host Bootstrap

Developer Workstation invokes Host Bootstrap over one-time administrator SSH access and then stops depending on that privileged credential.

ARCH_REFERENCE:Deployment Identities

Developer Workstation owns private key material while the host-side Deployment Identities registry owns only named public keys.
