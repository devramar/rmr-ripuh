# Distribution Lifecycle

ARCH_NODE:Distribution Lifecycle

`scripts/{build,check,package_release.py,release_check.py}` — build/gates/packages; `scripts/{install,update,uninstall}` — workstation lifecycle; `src/uninstall/{mod,windows}.rs`, `UNINSTALL.ps1` — host removal; `scripts/acceptance_ubuntu.sh` — destructive native gate. See `docs/releasing.md`.

ARCH_REFERENCE:Host Bootstrap

Package scripts include the native installer entrypoints.

E1f: Linux full purge delegates provider removal to the shared ownership-checked unplug; plain uninstall retains the provider and desired routes. External certificates, apt packages, DNS and account tunnels remain outside RIPUH ownership.
