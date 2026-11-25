# Application Management

ARCH_NODE:Application Management

Application Management is the trusted model that turns an operator-supplied application definition into a registered RIPUH application with a deterministic Unix identity and systemd unit.

## Boundary

Application definitions may choose application-local values such as description, entrypoint, retention policy, and loopback health endpoint. They may not choose arbitrary service users, systemd unit names, privileged host paths, or roots outside the approved RIPUH application/environment trees.

## Data flow

```text
raw TOML / CLI values
        ↓
ValidationPolicy
        ↓
validated AppConfig
        ↓
registry + generated systemd unit
        ↓
service/release operations derive identity from AppConfig
```

ARCH_REFERENCE:Privileged Boundary

Registration and unit installation are host mutations and therefore cross the constrained privileged helper. Read-only registry/status operations do not need that boundary.

ARCH_REFERENCE:Deployment Engine

The deployment engine trusts only validated `AppConfig` and derives the release root, `active-release` marker, entrypoint, health policy, and retention from it.
