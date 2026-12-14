# RIPUH

RIPUH manages native applications on ordinary hosts: register a service, upload an ordinary build archive, activate immutable releases and select earlier versions. The operating system owns process supervision. Applications own their persistent data and correctness; no application health probes are performed.

Package version **1.0.0 — unreleased development/beta**. Ubuntu is the validated primary workflow. Native Windows support is partial; see [platform status](docs/windows-support.md).

## Start here

Install the workstation client using the packaged `./install` or the source checkout’s `./scripts/install`. Prepare an Ubuntu host with SSH and an administrator account; obtain a compatible RIPUH server package. Then:

```sh
ripuhdev --quickstart
ripuhdev util bootstrap
ripuhdev my-server service create my-api
ripuhdev my-server my-api upload ./my-api.tar.gz --version 1.0.0
ripuhdev my-server my-api status
ripuhdev my-server my-api version list
ripuhdev my-server ssh
```

Inside the remote shell, `ripuh service list` and `ripuh my-api version list` use the same hierarchy. Append `--help` at any scope. Routine upload uses restricted SFTP, not admin SSH; successful transfer is not proof of successful activation. Provide application dependencies separately. Optional Nginx and TLS are independent of the core.

## Products and trust boundaries

| Executable | Responsibility |
| --- | --- |
| `ripuhdev` | Profiles, key references, bootstrap, admin SSH, archive preparation and restricted uploads |
| `ripuh` | Authoritative host configuration, registration, lifecycle, deployments and optional edge modules |
| `ripuh-host` | Native application launcher; Windows also hosts the privileged broker |
| `ripuh-priv` | Linux semantic privileged helper |

## Documentation

- [Architecture](ARCHITECTURE.md) — concepts and responsibilities; [Implementation](IMPLEMENTATION.md) — source navigation.
- [Operator quickstart](docs/quickstart.md), [native CLI and SSH](docs/native-cli.md), [service management](docs/service-management.md), [remote administration](docs/remote-administration.md).
- [Application runtime contract](docs/runtime-contract.md), [artifact preparation](docs/artifact-preparation.md), [version management](docs/version-management.md), [execution history](docs/execution-history.md).
- [Contributor guide](docs/contributing.md), [documentation strategy](docs/documentation%20strategy.md), [release procedure](docs/releasing.md), [roadmap](docs/roadmap.md), [milestone evidence](MILESTONE_STATUS.md), [review findings](docs/w42i-review.md).

## Development

```sh
./scripts/build
./scripts/check
python3 scripts/package_release.py --product ripuh
python3 scripts/package_release.py --product ripuhdev
```

Build server binaries against a compatible Ubuntu/glibc baseline. Windows x64/MSVC cross-builds use `./scripts/build windows`. See the contributor/release guides for full gates. Production release requires the committed lockfile, clean release gate and native disposable-host evidence; the package version alone is not a release claim.
