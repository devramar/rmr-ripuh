# Native CLI and interactive administrator sessions

The developer validated the native CLI extension and interactive SSH workflow on Ubuntu. The normal workstation workflow remains restricted to typed administration and SFTP deployment. The SSH shortcut is explicitly an ordinary administrator login, not a privileged RPC endpoint.

## Extended administration

```sh
ripuhdev my-server ssh
# Inside the server's shell:
sudo -v
ripuh service list
ripuh my-api status
ripuh my-api version list
ripuh my-api version set 1.0.0 --restart-now
sudo ripuh my-api logs --follow
exit
```

Credential resolution uses stored references and independent invocation-local overrides (`--admin-user`, `--admin-identity`, `--admin-ssh-host`, `--admin-port`, `--no-stored-credentials`). No platform probe, remote command, password storage, sudo preflight, or automatic root elevation. Requires an interactive terminal. SSH owns host-key verification, passphrase prompts and the terminal. It disables agent/X11/port forwarding and connection multiplexing by default, ignores configured remote commands, and returns the SSH session's exit status. Explicit deployment usernames and locally managed deployment keys are refused. SSH aliases are resolved by OpenSSH and server-side restricted-account policy remains authoritative. It does not establish an SSH management service or relax the server's access controls. A Windows SSH endpoint can be reached if independently configured, but this does not implement W6 typed administration.

Sudo authentication can normally be reused within a single remote terminal, subject to the machine's configured timeout, authentication policy and sudo implementation. No timestamp or passwordless-sudo policy is installed or changed. Use `sudo -v` when necessary. Native `doctor` and journal access may require `sudo`; mutations use the existing constrained privilege mechanisms. Do not launch interactive editors as root unless you deliberately intend the editor itself to run as root.

## Mirrored commands

| Workstation | Native host |
| --- | --- |
| `ripuhdev my-server service list` | `ripuh service list` |
| `ripuhdev my-server service create my-api` | `ripuh service create my-api` |
| `ripuhdev my-server service add my-api --from app.toml` | `ripuh service add my-api --from app.toml` |
| `ripuhdev my-server service remove my-api` | `ripuh service remove my-api` |
| `ripuhdev my-server my-api config show` | `ripuh my-api config show` |
| `ripuhdev my-server my-api config edit` | `ripuh my-api config edit` |
| `ripuhdev my-server my-api upload ./artifact.tar.gz` | `ripuh my-api upload ./artifact.tar.gz` |

Application status, start/stop/restart, enable/disable, logs, validate and version list/current/set already share their syntax. Native `doctor`, `edge`, `hooks`, `deploy-keys`, `updater`, install and uninstall remain host-specific operations; workstation profiles, credentials, bootstrap and deployment identities remain workstation operations. Use `--help` at any command scope, even before an application is registered. Native creation and editing use the existing private editor draft mechanism with server templates and registry validation, then commit validated snapshots through the native privileged helper. The initial environment is optional and never displayed in summaries. Windows retains the existing platform capability gates for config editing and initial environment injection.

Old native `list`, `add`, `remove`, `template`, `preflight`, `configure`, `<app> config`, `<app> releases` and `<app> rollback` spellings remain accepted (most are hidden from the main help). The typed workstation transport deliberately continues to use the established server spellings to maintain compatibility during staggered upgrades. Legacy low-level native mutation commands retain their former noninteractive behaviour. Newly registered applications cannot collide with reserved command names, including `service`, `ssh`, and `application`; existing registered names are not invalidated. Use the explicit `ripuh application <name> <command>` spelling for a legacy reserved application name.

## Native upload

```sh
ripuh my-api upload ./artifact.tar.gz --version 1.0.0 --git-commit abcdef1
tar -C ./build -czf - . | ripuh my-api upload - --version 1.0.1
```

Native upload uses the same bounded archive preparation, canonical manifest validation, optional metadata flags, checksum checks and immutable release rules as the workstation, but defaults to this host's runtime. Files are on the server, not the workstation. The native command invokes the existing local deployment operation synchronously, with the native privilege boundary; it neither opens SSH nor publishes an ingress ready marker. `--identity` only belongs to the workstation's restricted SFTP path. Native `deploy` remains available for an existing canonical archive and explicit checksum. The same server deployment transaction owns activation and rollback; no application health probes are introduced.

Upgrade server and workstation binaries. No additional configuration, unit migration, or data migration is required. `cargo test --test workstation_w4_2h_cli` covers offline help, TTY gates, stored/overridden credentials, SSH argument construction, exit propagation and reserved name compatibility. `cargo test --test workstation_w4_2f` exercises local archive preparation; `scripts/acceptance_ubuntu.sh` exercises native hierarchical registration, configuration display and a plain stdin deployment on a disposable VM. Live SSH and editor behavior require native testing.
