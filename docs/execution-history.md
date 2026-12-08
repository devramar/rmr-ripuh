# Native execution history — W4.2h

Status: Original Linux execution-history implementation validated by the developer; completed-outcome separation follow-up pending verification. Windows native trusted outcome recording remains outstanding. No application readiness/liveness checks are introduced.

## Operator workflow

Upgrade the server package and workstation. Installation migrates only exactly matching previously generated Linux units, reloads systemd, and does not restart running apps. To start tracking an existing app, run `ripuhdev <server> <app> restart`. Old releases without records are Unknown, not falsely labelled No completed run. The follow-up is compatible with existing units and records; it does not require a restart to preserve already completed history.

`ripuhdev <server> <app> version list` displays version, selection/protection state, RUNNING, LAST RUN STATUS and EXIT CODE. RUNNING is Yes, No, or Unknown, derived independently from the native state and release attribution. LAST RUN STATUS and EXIT CODE refer only to the last completed invocation. `version current` distinguishes recorded invocation identity from legacy inference. All existing administration credential requirements remain unchanged.

| Status | Meaning |
|---|---|
| No completed run | A newly installed release has no recorded completion (it may be running for the first time) |
| Succeeded | The last observed invocation completed with exit code zero and native success |
| Failed | Native service result reports failure; numeric process exit code when available |
| Stopped | A signal termination treated as successful by systemd; this cannot prove who sent the signal |
| Unknown | No trustworthy record, incomplete native metadata, or a legacy running-only record |

Systemd's existing `Restart=always` policy remains in place. Each native restart replaces only the live invocation binding. The previous completed failure and exit code remain visible until the next invocation finishes, even while the service is running. The table is a last-completed-invocation summary, not a complete crash log; use native service logs for detailed history. Exit status describes execution, not application correctness. A native exit after a successful deployment does not automatically roll back the release.

## Linux authority and lifecycle

The systemd unit invokes root-controlled `ripuh-host run-begin` in ExecStartPre, `ripuh-host app-tracked` as the service user in ExecStart, and `ripuh-host run-end` in ExecStopPost. The `!` command prefix changes user/group credentials while retaining the other applicable systemd sandbox restrictions. The privileged callbacks never execute application code. The unprivileged launcher resolves the trusted binding once and uses Unix exec as before. No process supervisor is added.

The unit's environment file is administrator-owned, trusted input. Because the same native EnvironmentFile applies to callbacks, known loader-affecting variables are removed with UnsetEnvironment and new or migrated managed environment files reject loader and reserved systemd invocation/result keys (`INVOCATION_ID`, `SERVICE_RESULT`, `EXIT_CODE`, `EXIT_STATUS`). App-specific loader options can instead be set in the unprivileged application entrypoint. Existing non-portable or reserved-key environment files need operator review before migration. Manual root configuration changes remain trusted; do not override native execution metadata or introduce untrusted privileged loader paths. The app cannot modify its unit, environment file, binding or records. The history contains release ID, invocation ID, start/end Unix timestamps, native result, exit code and signal, not environment values.

The root-controlled binding `execution-current.json` and `execution-history/<release>.json` are beside `active-release` in the install root, outside both releases and the app's writable home. Writes use atomic same-directory replacement. Each release retains one completed summary (or an initial no-completion marker); pruning removes its summary. A launch binds the release before exec; a subsequent selection cannot change attribution of that invocation's termination. A stale stop callback cannot overwrite another invocation's record. Missing or invalid history never fabricates success. A begin failure prevents a tracked launch without a valid binding; stop recording is best effort and logged by systemd. Abrupt shutdown can leave a stale live binding, but cannot erase a previously completed summary. A legacy Running summary from the original W4.2h writer is reported as Unknown; overwritten historical outcomes cannot be reconstructed from it. The existing binding remains usable by the stop callback. This is not a power-loss-durable event journal.

Existing selection pins remain the conservative pruning authority, not execution records. Native state is observed independently of management locks; a read may race a native restart. Custom modified units are not silently replaced during upgrades.

## Windows

The native SCM wrapper currently runs under the same service identity as its child, so it must not be granted write access to authoritative administrator-controlled records. Windows version reports retain their existing inference behaviour and show Unknown for execution outcomes without trusted records. A trusted broker/native event recording path needs a separate implementation and native acceptance; do not treat app-writable logs as authoritative. Remote Windows administration remains W6-gated.

## Validation

Run `cargo test --test workstation_w4_2h`, the existing version and runtime tests, and the full `scripts/check` gate. The disposable Ubuntu acceptance script now checks recorded invocation identity, attribution across deferred/immediate version changes, application write denial on tracking data, and a deliberate exit-code-7 release that fails once and then runs indefinitely after the native automatic restart, verifying Yes / Failed / 7 remains visible. Native restart/exit tests must be run on a rebuilt server distribution. Sudo policy remains operator-owned; no changes to sudo caching are made by RIPUH.
