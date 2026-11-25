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

W1 established the host foundation. W2 adds SCM application lifecycle and W3 adds the persistent local broker; see the acceptance sections below. Automatic ingress, SFTP restrictions, hooks/logs and Caddy remain later milestones.

## Platform mapping

```text
RIPUH concept              Linux                    Windows roadmap
service lifecycle           systemd                  SCM (W2)
privileged boundary         ripuh-priv + sudo         Ripuh.Host pipe broker (W3)
release activation          atomic symlink            NTFS junction/manifest (W4)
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
`Ripuh.Host`. W3 is not accepted until the full developer check and native LTSC tests
pass. W4 (NTFS release activation/ACL isolation) is next; W5 will reuse the persistent
host service for automatic ingress, not create another supervisor.
