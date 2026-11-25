# Platform Integration

ARCH_NODE:Platform Integration

Platform Integration is the boundary between RIPUH's shared deployment domain and native host facilities. Linux and Windows deliberately use different primitives beneath the same operator concepts; RIPUH does not model a fictional universal operating system.

## Shared contract

The domain owns application configuration, artifacts, releases, health, rollback, hooks, route intent and workstation host profiles. `CommandRunner` remains the lowest-level fakeable process seam.

ARCH_REFERENCE:RIPUH

Platform selection is explicit through `HostPlatform` and trusted `RipuhPaths`. Tests can construct isolated Linux or Windows layouts without environment-variable path overrides.

## Linux mapping

- systemd / journald
- Unix users, private passwd homes and permissions
- `ripuh-host app <name>` resolves the shared release marker and execs the app
- `ripuh-priv` + sudo
- apt
- OpenSSH SFTP
- Nginx + Certbot

## Windows mapping

Windows support is being introduced by the W0–W10 parity roadmap.

- W0/W1: platform identity, Program Files/ProgramData paths, Windows bootstrap/doctor, OpenSSH foundation and Windows packaging
- W2: native SCM lifecycle and per-app `ripuh-host.exe` wrapper; local elevated admin operations and Job Object containment (native acceptance pending)
- W3: `Ripuh.Host` SCM service and Administrator/SYSTEM-only local typed pipe; CLI app mutations through the broker, Linux privilege boundary unchanged (native acceptance pending)
- W4: atomic release-ID marker, manual ticketed deployment, per-app release ACL roots (native acceptance pending)
- W4.1: shared activation and launcher contract; OS-managed service profiles, standard app-data paths and runtime probe (native acceptance pending)
- W5–W7: ingress, deployment identities, hooks and logs
- W8: Caddy edge + automatic HTTPS
- W9/W10: distribution parity and Windows LTSC acceptance

The Windows compatibility floor is Windows 10 Enterprise LTSC 2021 x64, build 19044.
