# Service management (Linux)

Use matching current server/workstation builds. On a configured Ubuntu host, `ripuhdev <server> service create <app>` retrieves a server-generated TOML, opens a private local draft through VISUAL, EDITOR, or vi (Notepad on Windows workstation), preflights it and offers an optional initial environment editor. Invalid TOML can be reopened. Confirmation defaults to no. The server validates again under registry and app locks. No permanent app resources are created before confirmation.

```sh
ripuhdev test-vm service create dummy-api
ripuhdev test-vm service add dummy-api --from dummy-api.toml --environment-from dummy-api.env --non-interactive
ripuhdev test-vm dummy-api config edit
ripuhdev example-remote example-api env edit --restart-now
ripuhdev test-vm dummy-api enable
ripuhdev test-vm dummy-api disable
ripuhdev test-vm service remove dummy-api
```

`service add` and `service create` are alternatives. Enable/disable changes boot policy without starting/stopping the service. Configuration edit permits description, entrypoint and release retention changes; it does not move the installation, environment file or service identity, or restart an active process. An existing active release must contain a newly selected entrypoint. Config edit is not a data migration. Concurrent deployment/pruning and registry mutations are excluded while the server commits; preflight is advisory and does not hold a lock across the editor. Concurrent administrator TOML configuration edits are not revision-token protected; environment editing has a separate compare-and-replace protocol. Removal stops and unregisters but retains releases, env and home. Recovery from failed registration removes only transaction-created unit/registration/account and empty directories where safe; non-empty or changed resources and unsuccessful cleanup are reported. Abrupt process death may leave residue; no crash-proof journal is claimed.

Initial environment input is UTF-8, one KEY=VALUE per line with unique keys, comments allowed; native systemd quoting applies. Values never appear in the summary or argv. Existing environment files are not overwritten. Public routing is separate, using native or remote `edge` commands. Windows remote administration remains W6-gated. Editor command arguments are split on whitespace unless the entire editor setting is a literal executable path; complex shell expressions are unsupported.

## Editing an existing environment

```sh
ripuhdev example-remote example-api env edit
ripuhdev example-remote example-api env edit --restart-now
# Or from the server's own terminal:
ripuh example-api env edit --restart-now
```

The workstation command uses the configured **administrator** SSH identity and opens the server's editor in one interactive SSH terminal session. It does not download the secret file to the workstation. The server uses its own `VISUAL` or `EDITOR` (falling back to `vi`); run the native command as your ordinary administrator account, not as a root editor. Uploader credentials do not grant access. Noninteractive invocation is rejected; Windows server support remains W6-gated.

The native CLI captures a private snapshot from the privileged helper and creates a private draft (directory 0700, file 0600). The helper derives the path from the registered `environment_file` and refuses missing, linked, incorrectly owned or insecure files/directories. Existing files must be administrator-owned and mode 0600 or 0640 with the administrator group. After the editor exits, the portable UTF-8 single-line `KEY=VALUE` validator (1 MiB maximum, unique keys, no reserved execution keys) runs. Invalid edits can be reopened. Confirmation defaults to no; there is no printed secret diff. The helper validates again under the application lock and compares the captured revision before atomically replacing changed bytes with mode 0600. A conflicting edit is rejected rather than silently overwritten. This detects changed bytes/path, not an identical-byte ABA replacement or arbitrary concurrent manual root edits. Cancel, editor failure and unchanged content do not write or restart. Normal completion removes the draft; abrupt termination or editor-specific backups can leave private residue. Do not use a cloud-synchronizing editor or enable terminal/session recording when editing secrets. Host sudo/SSH audit policy remains outside RIPUH's control.

By default, the running process retains its old environment until its next start/restart. `--restart-now` requests the normal native restart **after** the new file is committed; it may start a stopped service. If the restart fails, the file remains saved and RIPUH reports the failure separately; it does not pretend that the edit was rolled back. No deployment, application config rewrite, daemon reload or edge reload is performed by a successful save. Inspect application status/logs and test its endpoints separately. No `env set`, `env unset` or `env show` command is exposed.

## Application health migration

No HTTP request, readiness or liveness probe is made by deployment or rollback. New configurations reject `[health]`; old registered TOML loads with a warning and strips the old field in memory. Use `config edit` and confirm to persist its removal. Existing `health.passed` and `health.failed` hook registrations are readable/removable, but cannot be enabled, manually tested or dispatched; replace them with relevant non-health hooks. Host `doctor` is unaffected. The historical injected engine test seam remains for regression coverage; production uses `AssumeHealthy` (no endpoint check or health phase/event). Transaction success records native activation success only; later process exit does not cause rollback. Native Linux exit history is described in [execution history](execution-history.md).

The upload interface accepts ordinary gzip tar archives or stdin and prepares canonical metadata automatically. See [artifact preparation](artifact-preparation.md).

## Native CLI

On the host itself, use `ripuh service list/add/create/remove` and `ripuh <app> config show/edit`. The native editor operates on the host's local terminal and retains the same confirmation and trusted provisioning boundary. See [Native CLI and SSH sessions](native-cli.md).
