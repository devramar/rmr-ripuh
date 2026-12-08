# Deployment Identities

ARCH_NODE:Deployment Identities

Root-owned registry of named deployment public keys; OpenSSH authorisation files are generated output. The associated account may upload artifacts but cannot administer services or obtain a shell. Revocation removes authorisation, not workstation private keys. Transport authentication is not artifact signing.

ARCH_REFERENCE:Automatic Ingress

Grants only restricted upload access to the ingress surface.

ARCH_REFERENCE:Developer Workstation

Receives public key material, not administrator or deployment private keys.
