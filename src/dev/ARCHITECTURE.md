# Developer Workstation

ARCH_NODE:Developer Workstation

`ripuhdev` owns the relationship between one workstation/CI environment and one or more RIPUH hosts. It stores host profiles and restricted deployment private keys locally, and optionally stores administrator username and local private-key path references. It never stores private key contents, passphrases or passwords.

W4.2b resolves stored administrator references first, then applies invocation-local overrides. `--no-stored-credentials` bypasses saved references; an explicit SSH alias also bypasses them to prevent sending a stored key to a different endpoint. Explicit private keys select public-key authentication with IdentitiesOnly; OpenSSH retains host-key verification and its own configuration. Routine uploads use the low-privilege `deploy` account.

The CLI has explicit pending commands for later workstation milestones. `util create-credentials` delegates Ed25519 generation and passphrase entry to OpenSSH; `credentials store/show/forget` manage only references, and forgetting never deletes or revokes keys. The password-first Ubuntu wizard is implemented in W4.2c; W4.2d implements typed Linux remote administration; Windows SSH integration remains W6-dependent.

## Trust establishment

A local deployment identity is an independent SSH keypair. Its private key remains beneath the current user's RIPUH configuration root; only the public half is registered on the VM. Multiple developers authorise separate keys rather than copying one private deployment key between machines.

`ripuhdev util bootstrap` combines local identity creation, administrator transport, server-package upload, remote `INSTALL`, optional edge-module selection, and a final restricted-SFTP connection test. Guided use probes Ubuntu and architecture before confirmation, then authorises and verifies a chosen administrative key and sudo. OpenSSH handles password and passphrase prompts and records host trust; the direct wizard bypasses SSH config aliases and rejects changed host keys. Only trusted local distribution packages are currently selectable. A new profile is committed after the restricted SFTP test; failed attempts retain local keys and partial remote changes for retry. Automation uses explicit flags.

## Remote administration

`AdminRequest` and `ApplicationRequest` describe a closed set of operations against the installed server CLI. Typed administrative operations have no arbitrary remote execute interface. The separate `ripuhdev <server> ssh` shortcut opens the administrator’s ordinary interactive login shell without sudo; it shares credential resolution and SSH protections, does not probe the platform, and does not change remote permissions or sudo policy. Administrative SSH uses resolved administrator references and disables forwarding/multiplexing; restricted deployment accounts and RIPUH-managed deployment keys are rejected. Linux arguments are quoted for the remote shell. Native server validation and privilege handling remain authoritative. Diagnostics, lifecycle changes and logs use explicit sudo, with noninteractive mode failing instead of waiting for a sudo password. Read-only capture avoids PTYs; interactive elevation and log follow stream output through OpenSSH. SSH and remote result codes are propagated, with a reserved code for sudo preflight failure.

The private configuration transfer building block accepts a bounded local file snapshot, stages through SSH stdin in a fresh mode-0700 directory, verifies SHA-256, invokes the server CLI and attempts cleanup. W4.2e exposes this through service registration and configuration editing with server preflight and confirmation. Temporary-directory cleanup cannot be guaranteed after process termination or loss of connectivity. Windows remote requests are capability-gated until W6. See `docs/remote-administration.md`.

## Routine deployment

`ripuhdev <server> <app> upload` resolves host, port, deploy user and private identity from the profile. W4.2f takes a bounded private snapshot of a gzip tar file or stdin, validates metadata against the target runtime, generates a canonical manifest for ordinary input, and preserves existing valid canonical bytes. It never needs administrator access to infer runtime. It uploads artifact/checksum before the `.ready` marker, preserving the server updater's completion boundary. See `docs/artifact-preparation.md`.

## Local product lifecycle

`ripuhdev` is installed independently from the VM product. Source/package scripts target a user-owned binary path; normal removal preserves connection profiles and private deployment identities, while explicit purge deletes that local trust material.

ARCH_REFERENCE:Automatic Ingress

Developer Workstation speaks the ready-marker protocol owned by Automatic Ingress; it never bypasses server-side artifact validation.

ARCH_REFERENCE:Host Bootstrap

Developer Workstation invokes Host Bootstrap over administrator SSH access and may request optional modules, routine deployment then stops depending on that privileged credential; explicit management operations continue to use administrator access.

ARCH_REFERENCE:Deployment Identities

Developer Workstation owns private key material while the host-side registry owns only named public keys.

ARCH_REFERENCE:Edge Delivery

During bootstrap the workstation may request Nginx/automatic TLS installation, but public route/certificate state remains owned and validated on the VM.

ARCH_REFERENCE:Distribution Lifecycle

Developer Workstation consumes the independent `dist/ripuhdev` product and user-local install/update/uninstall flow.
