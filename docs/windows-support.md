# Windows support

Windows is a native RIPUH target, not a WSL compatibility mode. The required first compatibility host is Windows 10 Enterprise LTSC 2021 x64 (21H2 / build 19044), with Windows 11 and Windows Server 2022+ expected as additional targets.

## Current implementation boundary — W0 + W1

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

W1 deliberately does **not** claim application SCM services, automatic ingress, deployment-account SFTP restrictions, hooks/logs, or Caddy. Doctor reports those later milestones as warnings rather than pretending they are installed.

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
