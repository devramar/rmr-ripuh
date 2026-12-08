# Service management (Linux)

Use matching current server/workstation builds. On a configured Ubuntu host, `ripuhdev <server> service create <app>` retrieves a server-generated TOML, opens a private local draft through VISUAL, EDITOR, or vi (Notepad on Windows workstation), preflights it and offers an optional initial environment editor. Invalid TOML can be reopened. Confirmation defaults to no. The server validates again under registry and app locks. No permanent app resources are created before confirmation.

```sh
ripuhdev test-vm service create dummy-api
ripuhdev test-vm service add dummy-api --from dummy-api.toml --environment-from dummy-api.env --non-interactive
ripuhdev test-vm dummy-api config edit
ripuhdev test-vm dummy-api enable
ripuhdev test-vm dummy-api disable
ripuhdev test-vm service remove dummy-api
```

`service add` and `service create` are alternatives. Enable/disable changes boot policy without starting/stopping the service. Configuration edit permits description, entrypoint and release retention changes; it does not move the installation, environment file or service identity, or restart an active process. An existing active release must contain a newly selected entrypoint. Config edit is not a data migration. Concurrent deployment/pruning and registry mutations are excluded while the server commits; preflight is advisory and does not hold a lock across the editor. Concurrent administrator edits are not revision-token protected. Removal stops and unregisters but retains releases, env and home. Recovery from failed registration removes only transaction-created unit/registration/account and empty directories where safe; non-empty or changed resources and unsuccessful cleanup are reported. Abrupt process death may leave residue; no crash-proof journal is claimed.

Initial environment input is UTF-8, one KEY=VALUE per line with unique keys, comments allowed; native systemd quoting applies. Values never appear in the summary or argv. Existing environment files are not overwritten. Public routing is separate, using existing `ripuh edge` commands; remote edge editing is not part of this increment. Existing environment editing is not yet remote. Windows remote administration remains W6-gated. Editor command arguments are split on whitespace unless the entire editor setting is a literal executable path; complex shell expressions are unsupported.

## Application health migration

No HTTP request, readiness or liveness probe is made by deployment or rollback. New configurations reject `[health]`; old registered TOML loads with a warning and strips the old field in memory. Use `config edit` and confirm to persist its removal. Existing `health.passed` and `health.failed` hook registrations are readable/removable, but cannot be enabled, manually tested or dispatched; replace them with relevant non-health hooks. Host `doctor` is unaffected. The historical injected engine test seam remains for regression coverage; production uses `AssumeHealthy` (no endpoint check or health phase/event). Transaction success records native activation success only; later process exit does not cause rollback. Native Linux exit history is described in [execution history](execution-history.md).

The upload interface accepts ordinary gzip tar archives or stdin and prepares canonical metadata automatically. See [artifact preparation](artifact-preparation.md).

## Native CLI

On the host itself, use `ripuh service list/add/create/remove` and `ripuh <app> config show/edit`. The native editor operates on the host's local terminal and retains the same confirmation and trusted provisioning boundary. See [Native CLI and SSH sessions](native-cli.md).
