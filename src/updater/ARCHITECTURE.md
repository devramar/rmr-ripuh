# Automatic Ingress

ARCH_NODE:Automatic Ingress

Consumes completed archive/checksum/ready uploads from an untrusted ingress account. The privileged consumer snapshots payloads without following links; malformed or failed entries are quarantined, successful entries removed. Upload completion is not activation completion.

ARCH_REFERENCE:Deployment Engine

Delegates validated canonical payloads to the same deployment transaction as local uploads.

ARCH_REFERENCE:Deployment Identities

Restricts ingress to authorised deployment identities.

ARCH_REFERENCE:Trusted Hooks

Reports receipt, rejection and updater errors without letting observers wedge ingress.
