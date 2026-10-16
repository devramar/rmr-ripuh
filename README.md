# RIPUH

**Ramar IP Update Handler** — a small-host application deployment supervisor for Linux VMs, with a separate workstation client for establishing and using deployment trust.

Current package version: **0.6.1**. The server roadmap is implemented through **Milestone 6**, including the workstation/bootstrap UX that makes a clean Ubuntu VM deployable through `ripuhdev`.

Nginx edge routing and Certbot/TLS remain Milestones 7 and 8.

## Product shape

```text
workstation / CI                           Ubuntu VM
----------------                           ---------
ripuhdev                                   ripuh
  host profiles                              apps/releases/hooks
  per-host SSH identity                      deploy-key registry
  one-time admin bootstrap          ──────►  host installer
  routine artifact upload           ──────►  restricted SFTP ingress
                                             │
                                             ▼
                                      systemd.path updater
                                             │
                                             ▼
                                      validate / activate
                                             │
                                      systemd + journald

                                           ripuh-priv
                                             constrained root helper
```

`ripuhdev` and `ripuh` deliberately have different responsibilities:

- **`ripuhdev`** runs on a developer/operator workstation. It owns local host profiles, private deployment keys, bootstrap/authorisation, connection tests, and uploads.
- **`ripuh`** runs on managed VMs. It owns applications, releases, deployment public keys, hooks, health, rollback, and host configuration.
- **`ripuh-priv`** is the fixed privileged semantic helper. It is not a general root command runner.

See [`ARCHITECTURE.md`](ARCHITECTURE.md), [`IMPLEMENTATION.md`](IMPLEMENTATION.md), [`docs/quickstart.md`](docs/quickstart.md), and [`docs/roadmap.md`](docs/roadmap.md).

## Build and test

```bash
cargo build --all-targets
cargo test --all-targets
```

Create a Linux server distribution and Linux `ripuhdev` client binary:

```bash
python3 scripts/package_release.py
```

The server bundle contains `ripuh`, `ripuh-priv`, `INSTALL`, and `manifest.json`. The client binary is published separately beside it because `ripuhdev` should not be installed on the VM.

## Fastest bootstrap flow

Assuming an existing Ubuntu VM administrator account/key:

```bash
ripuhdev init sportsfix-prod \
  --host api-vm.example.com \
  --identity devramar \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

When run from the repository root, `ripuhdev` automatically discovers the newest `dist/ripuh_*.tar.gz` server package. Otherwise provide `--server-package` explicitly.

`init`:

1. creates `~/.config/ripuh/hosts/sportsfix-prod.toml`;
2. creates an Ed25519 deploy key owned only by the current user;
3. uploads only the public half plus the RIPUH server package through the supplied admin SSH connection;
4. runs remote `INSTALL`;
5. registers the public key as the named `devramar` deployment identity;
6. removes remote bootstrap material;
7. verifies the restricted `deploy` SFTP connection.

The admin SSH credential is never persisted by RIPUH.

Routine deployment thereafter is just:

```bash
ripuhdev upload sportsfix-prod ./sportsfix-api_2026-10-16_0861_linux-x64.tar.gz
```

No sudo and no administrator SSH credential is involved. `ripuhdev` resolves host/user/key information from the profile, verifies or generates the SHA-256 sidecar data, uploads payload/checksum first, and sends the `.ready` marker last.

## Multi-user deployment access

Do not copy a deployment private key between machines. Each workstation gets its own identity:

```bash
ripuhdev host add sportsfix-prod \
  --host api-vm.example.com \
  --identity alice

ripuhdev identity create sportsfix-prod --identity alice

ripuhdev authorise sportsfix-prod \
  --identity alice \
  --admin-user vm-admin \
  --admin-identity ~/.ssh/admin.pem
```

The VM stores only named public keys:

```bash
ripuh deploy-keys list
ripuh deploy-keys add alice ./alice.pub
ripuh deploy-keys remove alice
```

Revocation therefore removes one developer without rotating every other developer's credential.

## Workstation CLI

```bash
ripuhdev init <profile> --host <host> --identity <name> <admin options>

ripuhdev hosts
ripuhdev host add <profile> --host <host> --identity <name>
ripuhdev host show <profile>
ripuhdev host remove <profile> [--purge-keys]

ripuhdev identity list <profile>
ripuhdev identity create <profile> [--identity <name>]
ripuhdev identity remove <profile> [--identity <name>]

ripuhdev authorise <profile> [--identity <name>] <admin options>
ripuhdev unauthorise <profile> [--identity <name>] <admin options>
ripuhdev test <profile> [--identity <name>]
ripuhdev upload <profile> <artifact> [--identity <name>]
```

Privileged workstation operations accept either:

```text
--admin-user <user> [--admin-identity <private-key>] [--admin-port <port>]
```

or an existing SSH config alias:

```text
--admin-ssh-host <alias>
```

These values are command-scoped and never written into the host profile.

## Server CLI

```bash
ripuh version
ripuh doctor
ripuh list

ripuh deploy-keys list
ripuh deploy-keys add <identity> <public-key>
ripuh deploy-keys remove <identity>

ripuh add sportsfix-api --from ./sportsfix-api.toml
ripuh remove sportsfix-api

ripuh sportsfix-api status
ripuh sportsfix-api start
ripuh sportsfix-api stop
ripuh sportsfix-api restart
ripuh sportsfix-api logs --follow
ripuh sportsfix-api health
ripuh sportsfix-api deploy ./artifact.tar.gz
ripuh sportsfix-api releases
ripuh sportsfix-api rollback [release]
ripuh sportsfix-api prune

ripuh hooks list
ripuh hooks add ./hook.sh --event deploy.failed --app sportsfix-api
ripuh updater status
```

## Local workstation state

On Unix the default layout is:

```text
~/.config/ripuh/
├── hosts/
│   └── sportsfix-prod.toml
└── keys/
    └── sportsfix-prod/
        ├── devramar       # 0600 private key
        └── devramar.pub
```

`$XDG_CONFIG_HOME` is honored when set. Windows path resolution is prepared around `%APPDATA%`, but Windows operation is not part of the current support target.

## Security boundary

The restricted `deploy` user is an upload transport identity, not an administrator. It has no interactive shell, sudo access, systemd control, hook access, or permission to mutate RIPUH's trusted configuration/release state.

Routine artifact upload does **not** require `sudo ripuhdev`; doing so would add no useful boundary while the same user can legitimately read their own deploy private key. Private keys are instead stored under a user-only configuration tree and are rejected on Unix if group/other permissions are present.

Cryptographic **artifact signing** is planned for RIPUH 1.1. It will be intentionally separate from SSH upload authentication so possession of a transport credential does not automatically equal authorisation to produce a release. See [`docs/roadmap.md`](docs/roadmap.md).

## Documentation and Git

The repository follows the SportsFix documentation/Git standards under [`docs/`](docs/). Architecture nodes use `ARCHITECTURE.md`; implementation maps use `IMPLEMENTATION.md`; AI-authored commits go through `scripts/agent_commit.py` and preserve the configured human reviewer identity.
