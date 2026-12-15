# Host Bootstrap

ARCH_NODE:Host Bootstrap

`INSTALL`, `INSTALL.ps1` — entrypoints; `src/install/mod.rs`, `system_files.rs` — Ubuntu policy and migration; `windows.rs` — native Windows installer; `src/doctor.rs` — read-only diagnostics. `src/dev/bootstrap.rs` and `manager.rs` handle remote onboarding.

ARCH_REFERENCE:Privileged Boundary

`install/system_files.rs` renders updater sudo policy; Windows installer establishes the broker.

E1f: native INSTALL supports `--cloudflare-credentials` and refuses conflicting explicit Nginx/Certbot selection before installing dependencies. Omitted provider flags preserve the current selection. The signed apt source is an operator prerequisite.
