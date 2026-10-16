# Deployment identity implementation

## Purpose

Maintain named public deployment keys and render OpenSSH's restricted authorized-key file from trusted configuration.

## Design

### `mod.rs`
`DeployIdentityName` constrains identity names used in filesystem paths and CLI arguments. `DeployKeyRegistry` stores one normalized public key per identity under `/etc/ripuh/deploy_keys` and atomically regenerates `/etc/ripuh/ssh/deploy_authorized_keys` with OpenSSH `restrict` options.

Adding the same key under the same identity is idempotent; attempting to silently replace an existing identity with different key material is rejected. Installer upgrades migrate the legacy flat key file into `legacy`, `legacy-2`, and subsequent identities when needed.
