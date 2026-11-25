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

W1 established the host foundation. W2 adds SCM application lifecycle; see the acceptance section below. Automatic ingress, SFTP restrictions, hooks/logs and Caddy remain later milestones.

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

W2 intentionally uses an elevated local terminal for mutations; no privileged broker yet. Registration uses the default per-app paths, creates a protected app directory and private environment file, registers the service for automatic boot startup but does not start it. The `current` directory is an ordinary administrator-staged directory in W2; do not use junctions or attempt automatic deployment. ACLs provision the service identity with read/execute access. Full NTFS ACL/reparse-point audit, immutable release activation and persistent writable data paths are W4 work. Hooks, captured stdout/stderr and remote bootstrap are also later work. Do not put this slice into production until native acceptance and later security milestones have passed.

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

W2 is not certified until Windows compilation, linking and the LTSC scenario pass. W3 is the next implementation milestone.
