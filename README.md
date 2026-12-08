# RIPUH

**Ramar IP Update Handler** turns a small Ubuntu host into a guarded application distributor while keeping standard Linux components authoritative. The same repository also builds **`ripuhdev`**, the workstation client used to bootstrap hosts, manage per-workstation deployment identities, and upload release artifacts.

Current package version: **1.0.0** (development/beta identifier, not a released or production-certified version). The implementation covers roadmap **Milestones 0 through 10**: the Ubuntu deployment platform, workstation bootstrap, optional Nginx/TLS modules, production hardening, and the 1.0 release gates.

## Product shape

```text
workstation / CI                              Ubuntu VM
----------------                              ---------
ripuhdev                                      ripuh
  host profiles                                 apps/releases/hooks
  user-only deploy identities                   deploy-key registry
  one-time admin bootstrap          ─────────►  installer / optional modules
  routine artifact upload           ─────────►  restricted SFTP ingress
                                                │
                                                ▼
                                         systemd.path updater
                                                │
                                                ▼
                                         validate / activate
                                                │
                                           systemd apps
                                                │
                             optional           ▼
                         DNS ───────────────►  Nginx :80/:443
                                                │
                                                ▼
                                         loopback app ports

                                              ripuh-priv
                                        constrained root helper
```

Responsibilities stay deliberately separate:

- **`ripuhdev`** — workstation profiles, private deployment keys, one-time privileged bootstrap/authorisation, connection tests, and uploads.
- **`ripuh`** — VM applications, releases, public deployment identities, hooks, rollback, optional edge routing/TLS, installation, doctor, and uninstall.
- **`ripuh-priv`** — fixed root-owned Linux semantic helper. It does not accept arbitrary shell commands or arbitrary systemd unit names.
- **`ripuh-host`** — native per-app launcher using the shared release marker; on Windows it also provides the privileged SCM broker.

See [`ARCHITECTURE.md`](ARCHITECTURE.md), [`IMPLEMENTATION.md`](IMPLEMENTATION.md), [`docs/quickstart.md`](docs/quickstart.md), and [`docs/roadmap.md`](docs/roadmap.md).

## Build, test and release gate

During development, use the repository wrappers so native and Windows cross-target behavior stay consistent:

```bash
./scripts/build                         # current host
./scripts/build windows                 # Windows x64/MSVC via cargo-xwin on Linux/macOS
./scripts/build windows --release       # release Windows binaries
./scripts/check                         # full local quality + cross-platform gate
```

`scripts/check` cleans first, then short-circuits through whitespace, rustfmt, native check, Clippy, native build/tests, script syntax, Windows `cargo xwin check`, and a linked Windows cross-build. Use `./scripts/check 2 5` for inclusive steps 2–5, `./scripts/check 2` to resume at step 2, or `--skip-windows` to omit steps 9–10 regardless of the requested range. Skipping assumes previous checks have already passed; it does not infer dependencies.

Before a 1.0 release, commit the Cargo-generated `Cargo.lock`, then run the strict gate from a clean checkout:

```bash
cargo generate-lockfile
python3 scripts/release_check.py
```

The gate adds rustfmt, Clippy-with-warnings-denied, release build/tests, script syntax checks, split distribution verification and worktree checks. Official server artifacts should be built on the oldest supported Ubuntu baseline; host-linked binaries built on newer Linux distributions may require a newer glibc than the target VM. The second release gate is the destructive disposable-Ubuntu scenario documented in [`docs/releasing.md`](docs/releasing.md).

Build production binaries and independent distribution trees:

```bash
python3 scripts/package_release.py
```

Or publish one product independently:

```bash
python3 scripts/package_release.py --product ripuh
python3 scripts/package_release.py --product ripuhdev
```

The server product can now be packaged natively on Linux or Windows. Windows W2 emits a `windows-x64` ZIP containing `ripuh.exe`, `ripuh-host.exe`, `INSTALL.ps1`, and `UNINSTALL.ps1`. W2 adds local SCM lifecycle; W3 adds the persistent Administrator/SYSTEM-only local broker; W4 adds manual immutable release deployment; W4.1 unifies release markers, launchers and account-owned persistent storage (native acceptance pending). Linux packages also include `ripuh-host`. See [runtime contract](docs/runtime-contract.md). Cross-package from Linux with `python3 scripts/package_release.py --platform windows --product ripuh`. See [Windows support](docs/windows-support.md). The workstation-only `ripuhdev` product can also be packaged on macOS.

The output is intentionally split:

```text
dist/
├── ripuh/
│   ├── 1.0.0/linux-x64/
│   │   ├── ripuh_1.0.0_linux-x64.tar.gz
│   │   └── ripuh_1.0.0_linux-x64.tar.gz.sha256
│   └── latest/linux-x64/
│       ├── ripuh_latest_linux-x64.tar.gz
│       └── ripuh_latest_linux-x64.tar.gz.sha256
│
├── ripuhdev/
│   ├── 1.0.0/linux-x64/
│   │   ├── ripuhdev
│   │   ├── ripuhdev.sha256
│   │   ├── install
│   │   ├── update
│   │   ├── uninstall
│   │   └── manifest.json
│   └── latest/linux-x64/
│       └── ...same directly-consumable workstation surface...
│
└── index.json
```

`latest/` contains copied files rather than symlinks so it works cleanly from ZIPs, object storage, or a simple static web server.


## Windows platform status

Native Windows support is being implemented against Windows 10 Enterprise LTSC 2021 x64 (build 19044) as the compatibility floor. W0/W1 established the foundation: platform-aware paths, Windows installer/doctor, OpenSSH Server capability setup, remote platform probing, and Windows host packaging.

From a Windows server distribution, run an elevated PowerShell session or simply invoke:

```powershell
.\INSTALL.ps1
```

The script elevates through UAC when necessary and delegates host mutation to `ripuh.exe install`. W2 adds application SCM services; W3 installs and starts the `Ripuh.Host` privileged broker; W4 adds manual deployment, rollback and persistent per-app data using the shared deployment engine. Automatic ingress and Caddy are intentionally not claimed yet. See [`docs/windows-support.md`](docs/windows-support.md).

`ripuhdev <profile> status --probe ...` can already detect and cache whether a configured administrator SSH endpoint is Linux or Windows; fully platform-blind Windows `ripuhdev util bootstrap` arrives with the restricted OpenSSH deployment flow in W6.

## Install `ripuhdev` from source

From a source checkout:

```bash
./scripts/install
```

This builds `ripuhdev --release` and installs it to:

```text
~/.local/bin/ripuhdev
```

Override with `RIPUHDEV_INSTALL_DIR` if required. Updates and removal use:

```bash
./scripts/update
./scripts/uninstall
```

Normal uninstall preserves host profiles and deployment private keys. Destructive local removal is explicit:

```bash
./scripts/uninstall --purge
```

A packaged `dist/ripuhdev/.../` folder contains the same three scripts beside its prebuilt client, so `install` copies the supplied binary rather than invoking Cargo.

## Bootstrap a VM

With an existing Ubuntu administrator connection:

```bash
ripuhdev util bootstrap sportsfix-prod \
  --host api-vm.example.com \
  --identity devramar \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem
```

When interactive, `ripuhdev util bootstrap` also asks whether the host should receive RIPUH-managed Nginx and automatic TLS. Automation can be explicit:

```bash
ripuhdev util bootstrap sportsfix-prod \
  --host api-vm.example.com \
  --identity devramar \
  --admin-user usr-ramar \
  --admin-identity ~/.ssh/azure-admin.pem \
  --edge \
  --auto-tls \
  --tls-email ops@example.com \
  --non-interactive
```

`--auto-tls` implies `--edge`.

Bootstrap creates an Ed25519 deployment identity, locates/uploads the server release, invokes the remote `INSTALL`, registers only the public key, removes temporary bootstrap material, and verifies the restricted `deploy` connection before publishing the workstation profile. Administrator private key contents and passphrases are never persisted; optional local username/key-path references are supported by W4.2b.

Routine deployment is then:

```bash
ripuhdev my-server my-api upload ./my-api.tar.gz --version 1.0.0
```

## Optional host modules

The base RIPUH host does not require a reverse proxy or Certbot.

Install Nginx later:

```bash
sudo ripuh install edge
```

Install automatic TLS later (installs Nginx if necessary):

```bash
sudo ripuh install auto-tls --email ops@example.com
```

RIPUH owns its generated Nginx config and route registry; Certbot is used in webroot mode and does not edit RIPUH's Nginx configuration.

### Edge routes

Register the app first, ensure it listens on loopback, then create a route:

```bash
ripuh edge route add api.example.com \
  --app sportsfix-api \
  --upstream http://127.0.0.1:7248
```

With automatic TLS:

```bash
ripuh edge route add api.example.com \
  --app sportsfix-api \
  --upstream http://127.0.0.1:7248 \
  --tls auto
```

For `--tls auto`, DNS must already resolve the hostname to the VM and inbound HTTP port 80 must be reachable so the ACME HTTP-01 challenge can succeed.

Useful edge commands:

```bash
ripuh edge status
ripuh edge routes
ripuh edge route show api.example.com
ripuh edge route edit api.example.com --app sportsfix-api --upstream http://127.0.0.1:7249 --tls auto
ripuh edge route remove api.example.com
ripuh edge test
ripuh edge reload
ripuh edge tls issue api.example.com
ripuh edge tls renew --dry-run
```

Route changes are transactional: RIPUH renders the candidate generation, runs `nginx -t`, and reloads Nginx only after validation. If validation/reload fails, the previous route/config is restored best-effort.

## Server uninstall and replacement

Remove the RIPUH control plane while preserving application registrations, releases, app services, configuration/state, and operational optional-module state:

```bash
sudo ripuh uninstall
```

This is the safe path for replacing the RIPUH binaries with a newer release: already-running applications continue to be supervised by systemd, the restricted `deploy` SSH policy remains active, and uploaded work can queue until the new package runs `INSTALL` and restores the updater.

Completely remove RIPUH-managed workloads and state:

```bash
sudo ripuh uninstall --purge
```

`--purge` stops/removes managed application units, app service users, RIPUH route/config/state/ingress data, updater units, and RIPUH-owned Nginx/Certbot integration files. It intentionally **does not apt-remove Nginx or Certbot**, because those packages may also serve non-RIPUH workloads. Let's Encrypt certificate storage is likewise left to Certbot rather than blindly deleting shared CA state.

## Multi-user deployment access

Do not copy a private deployment key between computers. Every workstation gets its own identity:

```bash
ripuhdev servers add sportsfix-prod --host api-vm.example.com --identity alice
ripuhdev sportsfix-prod identity create --identity alice
ripuhdev sportsfix-prod identity authorise \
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

Local state defaults to:

```text
~/.config/ripuh/
├── hosts/
│   └── sportsfix-prod.toml
└── keys/
    └── sportsfix-prod/
        ├── devramar       # 0600 on Unix
        └── devramar.pub
```

`$XDG_CONFIG_HOME` is honoured. Native Windows host support is now an active implementation workstream; workstation/platform seams keep normal `ripuhdev` usage independent of the remote host OS.

## Security boundary

The restricted `deploy` account can place completed upload material into ingress and nothing more. Deployment still requires server-side checksum/archive/manifest/app/release validation before activation. Application processes run under dedicated `ripuh-*` system users, while trusted hooks/config/systemd state remain outside app write authority.

Artifact signing is intentionally deferred to **1.1**. SSH keys answer who may transport bytes; signed deployments will answer who authorised those exact release bytes.

## Documentation and Git

The repository follows the SportsFix documentation/Git standards under [`docs/`](docs/). Architecture nodes use `ARCHITECTURE.md`, implementation maps use `IMPLEMENTATION.md`, and agent-authored commits use `scripts/agent_commit.py` while preserving the configured human reviewer identity.

### W4.2 workstation transition

W4.2a introduces host-first commands. W4.2b adds optional administrator references and key generation. Run `ripuhdev --help` or `ripuhdev --quickstart` for the new-machine setup guide (paged on a terminal). W4.2c adds the interactive password-first `ripuhdev util bootstrap` wizard for Ubuntu; local packages only. W4.2d exposes Linux remote doctor, service list, status, start/stop/restart, logs, config show and validate using administrative SSH. W4.2e implements Linux service creation/editing/removal and startup policy, with server-side preflight and optional initial environment files. Application HTTP health probes have been retired; native lifecycle failure recovery remains. W4.2f prepares ordinary gzip tar files or stdin with optional metadata and restricted credentials only. See `docs/artifact-preparation.md`. W4.2g adds explicit retained-version selection, deferred/immediate activation and conservative retention protection. See `docs/version-management.md`. W4.2h adds Linux native invocation attribution and independent running state and last-completed-run status/exit code in version listings. Existing units migrate on server installation; restart existing apps once to begin tracking. Windows trusted history is pending. See `docs/execution-history.md`. Upgrade both server and workstation for W4.2h.

```sh
ripuhdev my-server doctor
ripuhdev my-server service list
ripuhdev my-server my-api status
ripuhdev my-server my-api logs --follow
ripuhdev my-server my-api config show
```

These commands use stored administrator references or explicit admin overrides; uploads still use restricted SFTP. Doctor, service lifecycle changes and logs require sudo (interactive prompts on a terminal, `sudo -n` otherwise). Windows remote administration is gated until W6. See `docs/remote-administration.md` for transport and failure semantics.

### Native CLI and extended administrator sessions (W4.2h extension)

Use `ripuhdev <server> ssh` to open an ordinary administrator login shell using the stored references or explicit admin flags. Inside the host, `ripuh service list`, `ripuh service create <app>`, `ripuh <app> config show/edit` and other native application commands mirror the workstation hierarchy. The native `upload` command prepares a local archive or stdin and performs a synchronous native deployment. No SSH or deployment key is needed for local deployment. Existing native command spellings remain accepted. See [Native CLI and SSH sessions](docs/native-cli.md). Rebuild both distributions; no new service unit or state migration is required.
