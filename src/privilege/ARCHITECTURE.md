# Privileged Boundary

ARCH_NODE:Privileged Boundary

`ripuh-priv` is the narrow root boundary for RIPUH. The unprivileged CLI describes **semantic operations** such as “restart application X” or “deploy this already-open artifact stream”; it never supplies an arbitrary command, systemd unit, destination path, or shell fragment.

## Trust model

The helper reparses validated identifiers and reloads trusted application/hook configuration from fixed production roots. Elevated code never accepts environment-variable overrides for those roots.

Artifacts supplied by an operator are opened by the unprivileged process and streamed to the helper. Automatic ingress opens deploy-owned files with no-follow semantics before copying them to root-controlled staging.

ARCH_REFERENCE:Application Management

Service and unit identities are derived again from trusted application configuration after privilege escalation.

ARCH_REFERENCE:Automatic Ingress

The `updater` account receives only the sudo capabilities required to invoke fixed semantic helper operations. It never receives a general root shell or arbitrary `systemctl` permission.
