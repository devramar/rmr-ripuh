# Developer Workstation

ARCH_NODE:Developer Workstation

`src/bin/ripuhdev.rs` — hierarchical parser, help, quickstart and interactive workflows. `src/dev/manager.rs` — profile/identity/bootstrap/admin/upload orchestration. `src/dev/model.rs`, `registry.rs`, `paths.rs` — validated profiles and storage; `credentials.rs`, `bootstrap.rs` — key generation and first connection; `admin.rs` — typed application and edge requests, quoting and error handling; `editor.rs` — private drafts; `artifact.rs` — local archive preparation (also used by native upload). Tests: `tests/workstation_w4_2*.rs`.

ARCH_REFERENCE:Application Management

`dev/admin.rs` translates typed requests into the native CLI in `src/cli/mod.rs`.

ARCH_REFERENCE:Deployment Engine

`dev/artifact.rs` uses canonical validation in `deployment/artifact.rs`.

ARCH_REFERENCE:Edge Delivery

`dev/admin.rs` delegates validated edge requests to the native `edge` CLI; reads are unprivileged, while mutations and provider maintenance use administrator elevation.

The existing-server update path in `manager.rs` reuses distribution inspection and the native installer; see [server update](../../docs/server-update.md).

E1e: the existing update command continues to pass `--skip-system-upgrade`; the server installer now probes installed base prerequisites and avoids apt entirely when they are satisfied. CLI help includes generic examples and constraints for update, bootstrap, edge routes, tunnel import, upload and release selection.

E1f: `RemoteModules` accepts local tunnel JSON; the wizard selects none, Nginx or Cloudflare. Bootstrap validates the credential before key generation/remote mutations, stages via administrator SSH stdin with private permissions, passes only the staged path to INSTALL, and cleans staging before publishing the profile.

ENV: `edit_environment` opens the native `env edit` command in a single administrator SSH PTY without elevating the editor or capturing the environment on the workstation. See [service management](../../docs/service-management.md#editing-an-existing-environment).
