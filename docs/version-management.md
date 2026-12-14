# Explicit version management — W4.2g

Status: W4.2g developer validation passed. Install matching updated server and workstation binaries. Windows local commands are supported by the new broker operation; remote Windows administration remains gated on W6.

```bash
ripuhdev my-server my-api version list
ripuhdev my-server my-api version current
ripuhdev my-server my-api version set 1.0.0
ripuhdev my-server my-api version set 1.0.0 --restart-now
```

The equivalent native server commands are `ripuh my-api version ...`. They use typed privileged operations, not arbitrary remote commands. All workstation version operations require administrator SSH and sudo on Linux. No deployment-key privileges have been added. The legacy server-side `releases`, `rollback` and `prune` commands remain supported.

## Selection and activation

`set` validates an installed, exact release ID and configured entrypoint; it changes the trusted `active-release` marker atomically. It does not launch a stopped service or signal an existing process. `set --restart-now` starts/restarts using the existing native activation/recovery transaction. Repeating `set` for the already selected release without restart is harmless; repeating it with restart explicitly requests activation.

A native failure during immediate activation restores the prior observed running release when it can be inferred; otherwise it restores the prior selected release. A failure with no prior selection attempts to stop and clear the marker. Failed recovery is reported as degraded. As before, the deployment transaction has no endpoint health checks. A successful systemd restart (Type=simple) does not certify that application code has initialized or will remain running. The previous application home and release contents are never changed by version selection. Automatic upload may supersede a deferred selection.

`version current` reports selected release, running release and pending restart. `version list` additionally identifies installed releases and protection labels, with a dedicated RUNNING column independent of the last completed execution status and exit code. The `status` command's selected directory and current marker describe the next start, not necessarily the currently executing directory.

## Running identity and protection

Version selection does not introduce a new process wrapper. Linux prefers exact tracked invocation records. For legacy or unavailable records, before a selection change it may record systemd's InvocationID when the service's main PID is observed in its currently selected release directory. A stable matching native invocation permits an inferred running release after deferred selection. A process that changes working directory before observation, a racing/unobserved native restart, an unavailable `/proc` observation or a platform with no reliable invocation observation results in `unknown`, not a claim that the selected version is running. A stopped service reports no running release. With no pending protection record, a native active service is inferred to use the current marker under the managed launch contract. For tracked services exact Linux invocation binding and exit attribution take precedence; see [Execution history](execution-history.md).

`selection-pins.json` is a root-controlled record beside `active-release` and outside release directories and application-owned homes. Before any engine-driven marker replacement, the old and new versions are recorded. Multiple deferred selections accumulate possible live versions, including across workstation disconnections and server reboots. A managed successful native restart/stop clears the protection record. Mere time, a PID change or an unobserved native automatic restart does not clear it. Unreadable/corrupt protection state blocks prune and selection. Failed transactions preserve protection if recovery cannot be established. This deliberately favours excess retention over deleting potentially running files; it is not a power-loss-durable transaction journal.

Explicit prune protects selected, previous/recovery and pinned releases. Automatic prune occurs only after a successful restart and committed state; it protects the selected and prior recovery release. The configured retention limit may be exceeded. Deployment, version selection, prune and RIPUH lifecycle mutation share the same per-app lock. A competing operation receives a lock error, not overlapping mutation; the existing automatic updater may quarantine a conflicting upload, so retry after the operation completes. Direct manual filesystem or service-manager changes outside RIPUH are not coordinated by this lock. Read-only version reports use a consistent lock-protected snapshot; native process transitions can still occur independently.

## Verification

`cargo test --test workstation_w4_2g` covers deferred selection, retention below protected count, changed invocation, failed immediate activation, failed recovery, missing releases/entrypoints, first activation failure, corrupt records, busy locks and stopped services. `workstation_w4_2d` exercises typed SSH commands. The disposable Ubuntu acceptance script now selects an older release without changing PID, checks the version report, prunes, then activates it. Native tests must run against rebuilt packages. W4.2h adds per-release last-run status and exit codes on Linux.
