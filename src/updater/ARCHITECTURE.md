# Automatic Ingress

ARCH_NODE:Automatic Ingress

Automatic ingress turns an upload-only SFTP account into deployment work without polling. Uploaders place archive and checksum payloads first and create a `.ready` marker last. systemd path activation invokes one serialized updater pass.

## Trust boundary

The `deploy` account can only write ingress files. A ready filename is parsed into validated artifact identity; all archive/checksum paths are then derived beneath fixed RIPUH directories. The privileged consumer uses no-follow opens for deploy-owned payloads and copies them into root-controlled staging before inspection. Uploaded content never supplies a host destination path or command.

## Failure behavior

Every ready-directory entry is drained or quarantined, including malformed directories/symlinks/special files, so `DirectoryNotEmpty=` cannot be wedged by an ignored entry. Successful artifacts are removed from ingress after deployment; failed/rejected uploads are moved into an isolated quarantine directory with machine-readable rejection metadata.

ARCH_REFERENCE:Deployment Engine

Ingress reuses the exact same validated deployment engine as manual deployment.

ARCH_REFERENCE:Trusted Hooks

Artifact receipt/rejection and updater errors are observer events; notification failure cannot block quarantine or rollback.

ARCH_REFERENCE:Host Bootstrap

The installer creates the users, SSH restrictions, directory permissions, sudo policy, and systemd path/service units required by ingress.


ARCH_REFERENCE:Deployment Identities

Only public keys registered as Deployment Identities can authenticate to the restricted `deploy` account that writes ingress.

ARCH_REFERENCE:Developer Workstation

`ripuhdev <server> <app> upload` is the primary producer of the payload/checksum/ready sequence; server-side validation remains authoritative regardless of client behavior.
