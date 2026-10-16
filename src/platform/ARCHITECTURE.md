# Platform Integration

ARCH_NODE:Platform Integration

Platform Integration is the intentionally small seam between RIPUH domain logic and operating-system facilities. RIPUH 0.6 implements Ubuntu/systemd behavior while keeping the domain model independent of command execution details.

## Boundary

The project does not attempt to model a hypothetical universal operating system. Today, Linux-specific commands such as `systemctl`, `journalctl`, `apt-get`, and `useradd` remain explicit. Natural capability seams (`CommandRunner`, `PackageManager`, `UserManager`, `ServiceManager`) are the extension points for future platforms such as Windows.

ARCH_REFERENCE:RIPUH

Domain services depend on platform capabilities rather than embedding process-spawn logic throughout the codebase.
