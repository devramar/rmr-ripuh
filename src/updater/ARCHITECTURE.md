# Automatic Ingress

ARCH_NODE:Automatic Ingress

Automatic ingress turns an upload-only SFTP account into deployment work without polling. Uploaders place archive and checksum payloads first and create a `.ready` marker last. systemd path activation invokes one serialized updater pass.

## Trust boundary

The `deploy` account can only write ingress files. A ready filename is parsed into validated artifact identity; all archive/checksum paths are then derived beneath fixed RIPUH directories. Uploaded content never supplies a host destination path or command.

## Failure behavior

Every valid ready marker is drained. Successful artifacts are removed from ingress after deployment; failed/rejected uploads are moved into an isolated quarantine directory with machine-readable rejection metadata.

ARCH_REFERENCE:Deployment Engine

Ingress reuses the exact same validated deployment engine as manual deployment.

ARCH_REFERENCE:Trusted Hooks

Artifact receipt/rejection and updater errors are observer events; notification failure cannot block quarantine or rollback.

ARCH_REFERENCE:Host Bootstrap

The installer creates the users, SSH restrictions, directory permissions, sudo policy, and systemd path/service units required by ingress.
