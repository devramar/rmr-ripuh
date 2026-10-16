ARCH_NODE:Deployment Identities

## Boundary

Deployment Identities are named public SSH keys accepted by the restricted `deploy` account. RIPUH stores no corresponding private key on the VM.

The registry is root-owned and is the source of truth; OpenSSH's `deploy_authorized_keys` file is generated output. Uploaded artifacts cannot modify either location.

## Multi-user model

Every workstation or CI environment should create an independent deployment identity. Revoking one developer therefore removes one public key without rotating another user's private material.

SSH identity authorisation is transport-level permission only. It does not replace artifact validation and, beginning with the planned 1.1 signing feature, will remain separate from release authorisation.

ARCH_REFERENCE:Developer Workstation

Developer Workstation creates and retains the private half of each deployment identity and authorises only the public half remotely.

ARCH_REFERENCE:Automatic Ingress

Deployment Identities permit access only to the restricted SFTP ingress consumed by Automatic Ingress.
