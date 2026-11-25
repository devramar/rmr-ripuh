# Windows support

Windows is a native RIPUH target, not a WSL compatibility mode. The required first compatibility host is Windows 10 Enterprise LTSC 2021 x64 (21H2 / build 19044), with Windows 11 and Windows Server 2022+ expected as additional targets.

## Platform foundations — W0 + W1

Implemented foundations:

- explicit `HostPlatform` selection;
- trusted Windows paths under `C:\Program Files\Ripuh` and `C:\ProgramData\Ripuh`;
- Windows-aware `ripuh install` and `ripuh doctor`;
- Administrator/elevation validation;
- OpenSSH Server installation through Windows Capability APIs rather than Store/winget;
- baseline ProgramData ACL setup;
- native `INSTALL.ps1` / `UNINSTALL.ps1` package entrypoints;
- `windows-x64` RIPUH server ZIP packaging;
- `ripuhdev host probe` remote Linux/Windows detection cached in the host profile.

W1 established the host foundation. W2 adds SCM application lifecycle, W3 adds the persistent local broker, and W4 adds manual immutable artifact deployment; see the acceptance sections below. Automatic ingress, SFTP restrictions, hooks/logs and Caddy remain later milestones.

## Platform mapping

```text
RIPUH concept              Linux                    Windows roadmap
service lifecycle           systemd                  SCM (W2)
privileged boundary         ripuh-priv + sudo         Ripuh.Host pipe broker (W3)
release activation          atomic symlink            atomic release-ID file (W4)
automatic ingress           systemd.path              Ripuh.Host watcher (W5)
remote deployment           OpenSSH SFTP              Windows OpenSSH SFTP (W6)
app logs                    journald                  captured files (W7)
edge + auto TLS             Nginx + Certbot           Caddy (W8)
```

The full implementation sequence is maintained in the Obsidian Windows support roadmap. Repo code should keep Linux behavior stable while each Windows milestone reaches equivalent operator semantics.

## W2 — local SCM lifecycle (implementation; native acceptance pending)

`ripuh.exe` dispatches application operations to the native Windows SCM adapter. `ripuh-host.exe app <name>` implements the SCM service protocol, loads the registered config and launches the configured `.exe` under the virtual service account `NT SERVICE\Ripuh.App.<name>`. A suspended child joins a kill-on-close Job Object before execution; stop requests attempt a console CTRL_BREAK for up to ten seconds and terminate remaining job processes. Unexpected child exits report failure to SCM, which owns restart recovery. Status PID is the wrapper PID, not the child PID.

At the W2 boundary, mutations used an elevated local terminal directly. W3 now routes those mutations through the broker (still requiring an elevated Administrator token). Registration uses the default per-app paths, creates a protected app directory and private environment file, registers the service for automatic boot startup but does not start it. The `current` directory is an ordinary administrator-staged directory in W2; do not use junctions or attempt automatic deployment. ACLs provision the service identity with read/execute access. Full NTFS ACL/reparse-point audit, immutable release activation and persistent writable data paths are W4 work. Hooks, captured stdout/stderr and remote bootstrap are also later work. Do not put this slice into production until native acceptance and later security milestones have passed.

### Build and package from Arch

```bash
cargo fmt --all
./scripts/check
python3 scripts/package_release.py --platform windows --product ripuh
# Or package the already-built Windows release binaries:
./scripts/build windows --release
python3 scripts/package_release.py --platform windows --product ripuh --skip-build
```

The explicit Windows target reads `target/x86_64-pc-windows-msvc/release`, not native `target/release`. The ZIP includes `ripuh.exe` and `ripuh-host.exe`. `--platform current` retains native packaging behavior. Windows workstation packaging remains W9. The single `latest.json` per product points at the runtime most recently packaged; both runtime directories can coexist.

### Native W2 acceptance on disposable Windows 10 LTSC 2021

The manual `current` staging instructions here and in W3 apply to the historical W2/W3 snapshots only. On W4 or newer, use the W4 artifact procedure below.

Extract the server ZIP locally. From an elevated PowerShell terminal in the extracted directory:

```powershell
.\INSTALL.ps1
$Ripuh = 'C:\Program Files\Ripuh\ripuh.exe'
& $Ripuh doctor
& $Ripuh add w2-smoke --entrypoint Smoke.exe
$App = 'C:\ProgramData\Ripuh\apps\w2-smoke\current'
```

Copy a known harmless long-running Windows x64 console application to `$App\Smoke.exe` (or build one from the fixture below). Stage before rebooting; the service is configured to start automatically. The environment file at `C:\ProgramData\Ripuh\config\env\w2-smoke.env` accepts UTF-8 literal `KEY=value` lines, no shell expansion. Edit it in place; preserve its ACL. W2 supports executables without extra command-line arguments.

```powershell
Add-Type -TypeDefinition 'public static class Smoke { public static void Main() { System.Threading.Thread.Sleep(System.Threading.Timeout.Infinite); } }' -OutputAssembly (Join-Path $App 'Smoke.exe') -OutputType ConsoleApplication
& $Ripuh list
& $Ripuh w2-smoke start
& $Ripuh w2-smoke status
Get-CimInstance Win32_Service -Filter "Name='Ripuh.App.w2-smoke'" | Select-Object Name, State, StartName, ProcessId
& $Ripuh w2-smoke restart
& $Ripuh w2-smoke stop
& $Ripuh w2-smoke status
& $Ripuh w2-smoke start
```

Verify the virtual account, wrapper PID, child process, no leftover child after stop, and read-only application directory ACL (`icacls $App`). Test crash recovery by killing the child process, not the whole Windows host. Reboot a disposable machine and confirm SCM starts the staged app without login. Finally:

```powershell
& $Ripuh remove w2-smoke
```

Remove retains files; delete the test app directory and its env file manually before re-registering the same name. Plain uninstall refuses to remove the wrapper while applications remain registered. Purge removes managed services before data; stop registered applications before reinstalling a new wrapper. Full replacement-safe update/uninstall is W9. A bare `ripuh` command can be made available by adding `C:\Program Files\Ripuh` to PATH; this slice does not modify PATH.

The developer reported a successful 10/10 build/check pipeline for W2. The native LTSC scenario is still required; a cross-linked executable alone does not certify SCM behavior.


## W3 — persistent local privileged broker (implementation; native acceptance pending)

SCM now runs `Ripuh.Host` automatically as LocalSystem using `ripuh-host.exe host`.
Per-app services continue to use `ripuh-host.exe app <name>` and their own virtual
accounts; they never run as LocalSystem. Windows application mutations (`add`, `remove`,
`start`, `stop`, `restart`) now go through a typed broker rather than executing SCM
and registry changes in the CLI process. Read-only operations keep their existing path.
Linux continues to use its existing `ripuh-priv`/sudo boundary.

The local endpoint is `\\.\pipe\Ripuh.Host.v1`. A protected DACL grants access only to
SYSTEM and the built-in Administrators group; the service rejects remote pipe clients.
A filtered/non-elevated Administrator token is not sufficient. The client checks that
SCM owns the expected host definition and that the connected pipe server PID matches
SCM's running PID before sending the request. The client opens with identification-only
security QoS to prevent server impersonation. The server claims the first and only pipe
instance and retains it across requests. If the name is already occupied, startup fails
closed instead of adopting another endpoint.

The versioned JSON contract is deliberately small: ping, register validated application
configuration, remove, start, stop and restart. The host derives service names, uses
fixed trusted paths, checks the application registry and rejects reparse points at the
privileged path boundary. No arbitrary commands, caller-supplied SCM identities or
shell execution endpoint. Registration still uses W2's fixed per-app path restrictions.
Requests are serialized, with a 32 KiB frame limit, bounded connection/read/write waits,
and a client response deadline. Disconnects or timeouts do not roll back an already
executed operation; inspect state before retrying. Maintenance may fail if a long
operation is still running; retry after it completes. This initial pipe transport uses
bounded polling, not a general asynchronous RPC framework. Full ACL audit of existing
NTFS trees and durable audit logs remain later work (W4/W7). Keep W3 on a disposable
host with administrator-controlled state until these milestones pass.

### Native W3 acceptance

First stop all W2 app services, then run the new packaged `INSTALL.ps1` from an elevated
PowerShell terminal. Reinstall stops the owned broker before replacing the shared host
binary and starts it again after provisioning. If installation fails after stopping the
broker, correct the issue and rerun the installer. W9 will address transactional updates.

```powershell
$Ripuh = 'C:\Program Files\Ripuh\ripuh.exe'
Get-CimInstance Win32_Service -Filter "Name='Ripuh.Host'" | Select-Object Name, State, StartMode, StartName, ProcessId
& $Ripuh doctor
& $Ripuh add w3-smoke --entrypoint Smoke.exe
$App = 'C:\ProgramData\Ripuh\apps\w3-smoke\current'
Add-Type -TypeDefinition 'public static class Smoke { public static void Main() { System.Threading.Thread.Sleep(System.Threading.Timeout.Infinite); } }' -OutputAssembly (Join-Path $App 'Smoke.exe') -OutputType ConsoleApplication
& $Ripuh w3-smoke start
& $Ripuh w3-smoke status
& $Ripuh w3-smoke restart
& $Ripuh w3-smoke stop
```

Expected: `Ripuh.Host` is Running/Auto/LocalSystem, while `Ripuh.App.w3-smoke` has its
own virtual identity. In a non-elevated standard-user terminal, attempt the same
`start` operation; it must fail without starting the app. Try a remote SMB named-pipe
connection from a separate test machine; it must be denied. From the elevated terminal:

```powershell
Stop-Service -Name Ripuh.Host
& $Ripuh w3-smoke start  # must fail without directly invoking SCM
Start-Service -Name Ripuh.Host
& $Ripuh w3-smoke start  # must succeed through the broker
& $Ripuh w3-smoke stop
& $Ripuh remove w3-smoke
```

Repeat registration and remove with an invalid app name and an invalid entrypoint to
confirm validation. Check the existing W2 reboot and child-process tests. Test
uninstall on a disposable empty host and verify that SCM no longer contains
`Ripuh.Host`. The developer reported 10/10 for W3 after formatting. Native LTSC tests remain required. W4 uses this broker for manual deployment; W5 will reuse the persistent host service for automatic ingress, not create another supervisor.


## W4 — Windows immutable releases and manual deployment (implementation; verification pending)

Windows uses a regular `active-release` file containing only a validated release ID, replaced
atomically by the existing same-directory write helper. Linux retains the `current` symlink.
The service wrapper resolves the marker at launch and uses the concrete release directory as
its working directory. There is no junction and no symlink-creation privilege requirement.

```text
C:\ProgramData\Ripuh\apps\<app>\
  active-release              # absent before first successful activation
  releases\<release-id>\     # immutable to the application identity
  data\                       # writable by this app only
```

The virtual service identity receives RX on the application root and releases, Modify on its
own data directory, and RX on its own environment file. SYSTEM and Administrators retain full
control. `RIPUH_DATA_DIR` points at the persistent data directory; apps must put mutable files
there rather than beside the executable. Registration writes explicit protected DACLs;
manual deployment checks those root DACLs and extracts beneath `releases` so new files inherit
that application's release ACL. Release activation and pruning reject reparse points in the
target trees. Doctor checks managed layout root permissions and marker validity. Exhaustive
per-file ACL drift auditing is not implemented; the native ACL inheritance/isolation tests
below remain a gate. Application data contents are not walked by the deployer.

The elevated CLI copies the source archive into an Administrator/SYSTEM-only manual spool
(`state/staging/manual/<ticket>`). The broker receives only a UUID ticket, validated artifact
basename, app identity and checksum. It derives the path, independently validates the archive
and runs the shared deployment engine. Windows artifacts additionally reject case aliases,
reserved DOS names, alternate data stream syntax, backslashes, trailing dots/spaces and
short-name alias syntax. Archive names must use printable ASCII components, at most 64 levels
and 2048 relative-path characters. Runtime is `windows-x64` (not the .NET RID `win-x64`).

`deploy`, `releases`, `rollback` and `prune` now use the same CLI as Linux. The shared engine
continues to handle SHA-256, manifest checks, restart, health, rollback, state and retention.
Health requests do not follow redirects or use proxies; the configured endpoint is loopback.
If saving success state fails after activation, the engine attempts rollback rather than
leaving the new version selected while reporting failure. Hooks are still no-op on Windows
until W7. A failed first release clears the activation marker and stops the service; an absent
marker in a managed layout never launches the old W2 `current` directory. A legacy W2 app can
continue launching `current` until migrated: stop it and archive the nonempty legacy directory
outside the install root before deploying a managed artifact. If old ACLs differ from the
required policy, deploy refuses them; use a fresh disposable registration to test W4.

A response timeout/disconnect does not cancel a deployment. Inspect status, releases and
history before retrying. Unclaimed spool tickets and abandoned staging directories may require
Administrator cleanup after the broker is stopped. Activation is atomic at the pointer level,
not a durable transaction spanning SCM, the pointer and the JSON state across power loss;
crash reconciliation and ingress are the next milestone. Full Windows native acceptance is
still outstanding. Do not expose automatic upload or production workloads on this slice.

### Native W4 acceptance

Use a disposable Windows 10 LTSC 2021 machine, stop previously registered app services, and
install the W4 package. From an elevated PowerShell terminal:

```powershell
$Ripuh = 'C:\Program Files\Ripuh\ripuh.exe'
& $Ripuh doctor
& $Ripuh add w4-smoke --entrypoint Smoke.exe
$App = 'C:\ProgramData\Ripuh\apps\w4-smoke'
```

Create a small archive for each version, containing a known long-running Windows x64 executable
named `Smoke.exe` and this manifest (UTF-8 without BOM). For real rollback tests use a health
check configured via `ripuh add --from <toml>` before registration, as described in the
quickstart. The test fixture should bind its health endpoint to loopback and return a failing
HTTP status in one version.

```json
{"schema":1,"application":"w4-smoke","version":"v1","createdUtc":"2026-11-26T00:00:00Z","runtime":"windows-x64","configuration":"Release"}
```

With `artifact.json` and `Smoke.exe` in a scratch directory (not beneath `apps`):

```powershell
$Archive = Join-Path $PWD 'w4-smoke_v1_windows-x64.tar.gz'
tar.exe -czf $Archive artifact.json Smoke.exe
(Get-FileHash -Algorithm SHA256 $Archive).Hash.ToLowerInvariant() | Set-Content -Encoding ASCII "$Archive.sha256"
& $Ripuh w4-smoke deploy $Archive
& $Ripuh w4-smoke releases
& $Ripuh w4-smoke status
Get-Content (Join-Path $App 'active-release')
icacls.exe $App
icacls.exe (Join-Path $App 'releases\v1') /T
icacls.exe (Join-Path $App 'data')
```

Expected: v1 is current, SCM is running, working directory is the concrete v1 release,
`active-release` contains `v1`, and app account access is RX for releases and Modify for data.
Deploy v2 with a matching manifest/version/checksum. Confirm v2 is selected, v1 remains intact,
and data persists. Run `ripuh w4-smoke rollback v1`; verify the process is restarted into v1.
Deploy a failing-health v3; command must return nonzero, v1 remains active and healthy, and
status reports rollback. Also test a failing first deployment in a fresh app: no active marker,
no fallback to W2 files. Try a bad hash, wrong runtime, duplicate version, case-aliased version
and malicious archive paths; all must fail without switching the marker. Test `prune` with a
small retention setting and verify the active release is retained. Test reboot recovery.

For isolation, run two harmless test apps under their actual SCM identities. In app A, attempt
to write to its own executable/release directory, own marker, app B's data and environment
file, and to the manual spool. All must be denied. Writing its own data directory must work;
verify persistence across deployment and rollback. Inspect actual owner/inherited ACLs for
all files with `icacls /T`; do not infer isolation from a successful cross-build. Repeat
`doctor` after deliberate root ACL drift on the disposable host and verify it reports failure.
Restore the test ACLs or dispose of the machine. W5 is gated on successful W4 build and native
runtime/ACL acceptance.
