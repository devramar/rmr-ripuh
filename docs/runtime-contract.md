# Unified application runtime (beta)

RIPUH manages installation, immutable executable releases, service identity and lifecycle. Applications own their configuration, persistent data, caches and schema migrations. No RIPUH-specific environment variable is required. This is a clean-development layout; there is no migration from prior `current` symlinks or manually staged directories.

## Launch and storage contract

| Concept | Linux (Ubuntu) | Windows (LTSC 2021 x64) |
| --- | --- | --- |
| Launch selection | `active-release` containing one validated release ID | Same |
| Installation directory | `/opt/ripuh/apps/<app>/releases/<release>` | `C:\ProgramData\Ripuh\apps\<app>\releases\<release>` |
| Launcher | `/usr/lib/ripuh/ripuh-host app-tracked <app>`; exec replaces launcher (W4.2h) | `ripuh-host.exe app <app>`; SCM wrapper/Job Object |
| Working directory | Concrete selected release | Same |
| Identity | Derived non-login user/group | `NT SERVICE\Ripuh.App.<app>` |
| Persistent home | `/var/lib/ripuh/homes/<app>` (owner-only `0700`, passwd home) | OS-managed service account profile |
| Config | `$XDG_CONFIG_HOME` or `~/.config` | `%APPDATA%` |
| Persistent local data | `$XDG_DATA_HOME` or `~/.local/share` | `%LOCALAPPDATA%` |

Release and activation metadata are read-only to application identities. Home/profile storage is outside the install tree and is never traversed by the deployment engine. The Linux launcher starts with the credentials assigned by systemd and preserves its environment when executing the selected program. W4.2h binds the release to the systemd invocation before launch and records the native stop result; see [Execution history](execution-history.md). The Windows launcher resolves known folders as its own service identity, verifies that they are within its real profile and can be written, and passes the standard user environment defaults to the child. SCM is responsible for loading the profile, not a custom RIPUH profile emulator. This must be validated with two separate virtual accounts on LTSC. Operator-supplied environment files may explicitly override standard environment defaults; such configuration is the operator's responsibility. Applications create their own subdirectories on demand.

Do not write beside the executable. Include versioned assets/configuration defaults in the artifact and resolve relative paths against the working directory. Rolling back selects an earlier executable release; it does not undo application data or database migrations. Removal of an app registration and pruning preserve its home/profile; Linux full `uninstall --purge` deliberately deletes RIPUH's state root (including homes), so back up persistent data first. Windows profiles are OS-managed and are not removed by release management. The restricted upload identity still has no direct shell, release, home or service-management access; Windows restricted OpenSSH ingress is W6, not yet enabled.

## Native acceptance probe

Build the provided ordinary Rust fixture (no RIPUH dependency at runtime):

```bash
cargo build --release --example runtime_probe
cargo xwin build --release --target x86_64-pc-windows-msvc --example runtime_probe
```

The binaries are `target/release/examples/runtime_probe` and `target/x86_64-pc-windows-msvc/release/examples/runtime_probe.exe`. Register an app named `runtime-probe`, choosing the matching binary name as its entrypoint. Package it with `artifact.json` using the usual artifact contract; create v1, v2 and v3 as separate releases, with matching runtime (`linux-x64` or `windows-x64`) and SHA-256. On Windows use the manual-deployment steps in [Windows support](windows-support.md); on Linux use [quickstart](quickstart.md). Run elevated commands where appropriate. Use a clean/disposable host and do not expose production ingress yet.

After starting/deploying, inspect `ripuh runtime-probe status` and the probe's `report.json` inside `<config>/ripuh-runtime-probe/`. It reports the actual working directory, executable, account environment, home, config/data paths, and attempted writes. The file `<data>/ripuh-runtime-probe/starts.txt` appends the working directory at every start. On Linux the config directory is `/var/lib/ripuh/homes/runtime-probe/.config` unless explicitly overridden. On Windows obtain the service's native profile path from the service account's SID under `HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList` (or locate it using the report). Do not substitute an admin's `%APPDATA%`.

Acceptance sequence:

1. Register fresh; starting before initial deployment must not run an unmanaged executable.
2. Deploy v1 and v2. Check the marker and report both identify the concrete release directory. All home/config/data write attempts should succeed; release and install-root writes should fail. No `RIPUH_DATA_DIR` should be injected.
3. Roll back v1 and prune non-active releases (configure `keep_releases = 1` on a disposable probe if needed). Check the home and report persist and the working directory returns to v1. Check the append-only starts file retains earlier starts.
4. Register a second probe (distinct name and artifact metadata). Check different account homes/profile paths. Set `RUNTIME_PROBE_OTHER_HOME` in each app's operator-controlled environment file to the other's actual home. Restart; `other_home_writable` must be false. Test that reads and writes to the other private home and secrets are denied; on Windows also verify ACL inheritance with `icacls`.
5. Verify Linux systemd PID identifies the actual executable (not a second supervisor), and Windows SCM wrapper/Job Object handles stop, crash recovery and reboot. Verify restart after replacement Linux uninstall still works because the launcher remains installed.
6. For a JVM-based app, record `System.getProperty("user.home")`, `System.getenv("HOME")`, `System.getenv("USERPROFILE")`, `APPDATA` and `LOCALAPPDATA` inside the service context; verify Java resolves the same account home and can create files via its conventional app-data methods. Windows virtual-account profile behavior and Java's OS lookup must be tested on real LTSC; if SCM does not supply separate usable profiles, revise the service-identity provisioning before declaring W4.1 accepted.
7. Validate existing checksum rejection and native activation failure recovery scenarios. Check release/marker mutation is denied to app identities and deploy SSH access remains as restricted as before on Linux. The W6 Windows SFTP account must meet the same restriction independently.

`cargo check` or cross-linking alone cannot prove account isolation, SCM profile behavior, reboot recovery or effective ACLs. Native acceptance is required.
