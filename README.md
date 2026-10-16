# RIPUH

Ramar IP Update Handler.

This ZIP implements **Milestone 0** and **Milestone 1** from the RIPUH 1.0 roadmap:

- one Rust package / shared library;
- `ripuh` operator CLI;
- constrained `ripuh-priv` helper;
- typed application configuration and validation;
- `/etc/ripuh/apps` registry;
- generated systemd units;
- systemd lifecycle/status management;
- journald logs;
- read-only `doctor`;
- `CommandSpec` + injectable `CommandRunner`;
- `PackageManager`, `UserManager`, and `ServiceManager` seams;
- fake/recording command runner tests.

Artifact deployment, release symlinks, health execution/rollback, hooks, updater ingress,
installer bootstrap, Nginx and Certbot are deliberately later milestones.

## Build

```bash
cargo build
cargo test
```

Both binaries are produced:

```text
target/debug/ripuh
target/debug/ripuh-priv
```

Milestone 6 will provide the clean-host installer. Until then, mutating CLI commands expect the
privileged helper at its production path. For a disposable development VM, install the helper
explicitly after building:

```bash
sudo install -d -o root -g root -m 0755 /usr/lib/ripuh
sudo install -o root -g root -m 0755 target/debug/ripuh-priv /usr/lib/ripuh/ripuh-priv
```

You can then run `target/debug/ripuh` as your normal administrative user; mutations invoke the
fixed helper path through `sudo`. Production sudoers/bootstrap policy is intentionally deferred to
the installer milestone.

## CLI

```bash
ripuh version
ripuh doctor
ripuh list

ripuh add sportsfix-api --entrypoint SportsFix.Api
ripuh add sportsfix-api --from ./sportsfix-api.toml
ripuh remove sportsfix-api

ripuh sportsfix-api config
ripuh sportsfix-api validate
ripuh sportsfix-api status
ripuh sportsfix-api start
ripuh sportsfix-api stop
ripuh sportsfix-api restart
ripuh sportsfix-api logs
ripuh sportsfix-api logs --follow
ripuh sportsfix-api logs --since 1h -n 200
```

`ripuh add` defaults to:

```text
install_root     /opt/ripuh/apps/<app>
working directory /opt/ripuh/apps/<app>/current
service_user     derived from <app> (normally ripuh-<app>)
environment_file /etc/ripuh/env/<app>.env
```

The application executable is therefore expected at:

```text
/opt/ripuh/apps/<app>/current/<entrypoint>
```

Milestone 2 will make RIPUH create and switch `current` through immutable releases. For
Milestone 1, the executable/current layout can be prepared manually.

## Privilege model

Read-only status/log/config operations run directly. Mutating operations ask `sudo` to
run `ripuh-priv`, which independently reloads the trusted application config and derives
the service name. The caller cannot pass an arbitrary systemd unit to the helper.

`ripuh-priv` intentionally ignores environment-based path overrides. The operator CLI also
uses the configured root-owned helper path rather than discovering a sibling executable.
Tests inject isolated filesystem roots, explicit helper paths, and fake command runners through
library constructors instead.

The complete production installer/sudoers/user-account bootstrap remains Milestone 6.

### Service identity

Application service users are derived from the application name and are not freely selectable.
For normal app names the identity is `ripuh-<app>`. Long names are shortened with a stable
non-cryptographic identity suffix so the Linux username remains at most 32 bytes. This prevents
a registered app from borrowing another app's Unix identity.

## Snapshot validation

See [`MILESTONE_STATUS.md`](MILESTONE_STATUS.md). The environment that generated this ZIP did
not have a Rust toolchain available, so the authored tests could not be executed here. Run
`cargo build --all-targets && cargo test --all-targets` as the first local verification step.
