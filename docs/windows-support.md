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
- `ripuhdev <server> status --probe` remote Linux/Windows detection cached in the host profile.

W1 established the host foundation. W2 adds SCM application lifecycle, W3 adds the persistent local broker, and W4 adds manual immutable artifact deployment; see the acceptance sections below. Automatic ingress, SFTP restrictions, hooks/logs and Caddy remain later milestones.

## Platform mapping

```text
RIPUH concept              Linux                    Windows roadmap
service lifecycle           systemd                  SCM (W2)
privileged boundary         ripuh-priv + sudo         Ripuh.Host pipe broker (W3)
release activation          atomic release-ID file    atomic release-ID file (W4.1)
application launcher        ripuh-host (exec)         ripuh-host.exe (SCM)
persistent user storage     private account home      native account profile
automatic ingress           systemd.path              Ripuh.Host watcher (W5)
remote deployment           OpenSSH SFTP              Windows OpenSSH SFTP (W6)
app logs                    journald                  captured files (W7)
edge + auto TLS             Nginx + Certbot           Caddy (W8)
```

The full implementation sequence is maintained in the Obsidian Windows support roadmap. Repo code should keep Linux behavior stable while each Windows milestone reaches equivalent operator semantics.

## W2 — local SCM lifecycle (implementation; native acceptance pending)

`ripuh.exe` dispatches application operations to the native Windows SCM adapter. `ripuh-host.exe app <name>` implements the SCM service protocol, loads the registered config and launches the configured `.exe` under the virtual service account `NT SERVICE\Ripuh.App.<name>`. A suspended child joins a kill-on-close Job Object before execution; stop requests attempt a console CTRL_BREAK for up to ten seconds and terminate remaining job processes. Unexpected child exits report failure to SCM, which owns restart recovery. Status PID is the wrapper PID, not the child PID.

Applications are now registered and deployed through the W4.1 procedure below; there is no manually staged `current` layout. Native W2 lifecycle checks remain part of the combined acceptance procedure: inspect the virtual service account, wrapper PID, process containment, stop/restart, crash recovery and reboot without login. The developer previously reported a successful W2 compile/build pipeline, not native runtime acceptance.

### Windows distribution from Linux

```bash
python3 scripts/package_release.py --platform windows --product ripuh
```

The explicit Windows target reads `target/x86_64-pc-windows-msvc/release` and includes `ripuh.exe`, `ripuh-host.exe`, `INSTALL.ps1`, and `UNINSTALL.ps1`. Windows workstation distribution remains W9. Both runtime directories can coexist.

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

After installing a clean W4.1 distribution, inspect `Ripuh.Host` with `Get-CimInstance Win32_Service -Filter "Name='Ripuh.Host'"`; it must be Running/Auto/LocalSystem. Register and deploy the probe using the procedure below. Verify elevated operators can start/stop through the broker, non-elevated operators cannot mutate services, and stopping the broker causes CLI mutations to fail rather than falling back to direct SCM operations. Remote named-pipe connections must fail. Test broker reboot recovery and owned-service uninstall on a disposable host. The developer reported W3 10/10 after formatting; native Windows tests remain outstanding.

## W4 — Windows immutable releases and manual deployment (implementation; verification pending)

Both Linux and Windows use a regular `active-release` file containing only a validated release ID, replaced
atomically by the existing same-directory write helper.
The service wrapper resolves the marker at launch and uses the concrete release directory as
its working directory. There is no junction and no symlink-creation privilege requirement.

```text
C:\ProgramData\Ripuh\apps\<app>\
  active-release              # absent before first successful activation
  releases\<release-id>\     # immutable to the application identity
```

The virtual service identity receives RX on its application root, releases and own environment file; SYSTEM and Administrators retain full control. Registration writes protected DACLs; manual deployment checks root DACLs and extracts beneath `releases` so new files inherit the application ACL. Release activation and pruning reject reparse points. Doctor checks managed root permissions and marker validity. Exhaustive per-file ACL drift auditing and native effective-access checks remain outstanding.

W4.1 removes the writable directory underneath the install root and the custom data environment variable. SCM loads the service account profile; the launcher queries the current token's actual profile and known folders, rejects known built-in profile fallbacks and tests the profile, roaming and local directories for write access. The child receives standard `USERPROFILE`, `APPDATA`, and `LOCALAPPDATA` defaults. No privilege escalation occurs in the application launcher. Explicit operator environment-file overrides remain possible. LTSC must demonstrate distinct native profiles and Java `user.home` before the runtime guarantee is considered accepted; a missing/unusable profile fails startup rather than inventing a fake one. See [Runtime contract](runtime-contract.md).

The elevated CLI copies the source archive into an Administrator/SYSTEM-only manual spool
(`state/staging/manual/<ticket>`). The broker receives only a UUID ticket, validated artifact
basename, app identity and checksum. It derives the path, independently validates the archive
and runs the shared deployment engine. Windows artifacts additionally reject case aliases,
reserved DOS names, alternate data stream syntax, backslashes, trailing dots/spaces and
short-name alias syntax. Archive names must use printable ASCII components, at most 64 levels
and 2048 relative-path characters. Runtime is `windows-x64` (not the .NET RID `win-x64`).

`deploy`, `releases`, `rollback` and `prune` now use the same CLI as Linux. The shared engine
continues to handle SHA-256, manifest checks, restart, rollback, state and retention.
Application-level probes have been retired. Native transaction failure recovery is retained.
If saving success state fails after activation, the engine attempts rollback rather than
leaving the new version selected while reporting failure. Hooks are still no-op on Windows
until W7. A failed first release clears the activation marker and stops the service; a missing marker never launches any unmanaged directory. There is no migration or compatibility fallback for earlier development snapshots.

A response timeout/disconnect does not cancel a deployment. Inspect status, releases and
history before retrying. Unclaimed spool tickets and abandoned staging directories may require
Administrator cleanup after the broker is stopped. Activation is atomic at the pointer level,
not a durable transaction spanning SCM, the pointer and the JSON state across power loss;
crash reconciliation and ingress are the next milestone. Full Windows native acceptance is
still outstanding. Do not expose automatic upload or production workloads on this slice.

### Native W4.1 acceptance

Use a disposable Windows 10 LTSC 2021 machine, stop previously registered app services, and
install the W4.1 package. From an elevated PowerShell terminal:

```powershell
$Ripuh = 'C:\Program Files\Ripuh\ripuh.exe'
& $Ripuh doctor
& $Ripuh add w4-smoke --entrypoint Smoke.exe
$App = 'C:\ProgramData\Ripuh\apps\w4-smoke'
```

Build the runtime probe described in [Runtime contract](runtime-contract.md), or use a known long-running Windows x64 test executable
named `Smoke.exe`. Create a small archive for each version containing the executable and this manifest (UTF-8 without BOM). For recovery tests use an invalid entrypoint artifact (rejected before activation), and separately simulate a native activation failure on a disposable host. A later application exit is not an automatic release rollback.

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

```

Expected: v1 is current, SCM is running, working directory is the concrete v1 release,
`active-release` contains `v1`, and app account access is RX for releases. Use the runtime probe to verify profile access.
Deploy v2 with a matching manifest/version/checksum. Confirm v2 is selected, v1 remains intact,
and data persists. Run `ripuh w4-smoke rollback v1`; verify the process is restarted into v1.
Deploy an invalid v3 (missing the configured entrypoint); the command must return nonzero, v1 remains selected, and
status reports a rejected/failed deployment (no activation rollback is needed before publication). Also test a failing first deployment in a fresh app: no active marker,
no fallback to an unmanaged directory. Try a bad hash, wrong runtime, duplicate version, case-aliased version
and malicious archive paths; all must fail without switching the marker. Test `prune` with a
small retention setting and verify the active release is retained. Test reboot recovery.

For isolation, run two harmless test apps under their actual SCM identities. In app A, attempt
to write to its own executable/release directory, own marker, app B's profile and environment
file, and to the manual spool. All must be denied. Writing its own profile and standard app-data directories must work;
verify persistence across deployment and rollback. Inspect actual owner/inherited ACLs for
all files with `icacls /T`; do not infer isolation from a successful cross-build. Repeat
`doctor` after deliberate root ACL drift on the disposable host and verify it reports failure.
Restore the test ACLs or dispose of the machine. W5 follows W4.1 developer verification; native runtime/ACL acceptance remains a required gate before production or exposure of automatic ingress.
