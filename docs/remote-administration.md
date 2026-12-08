# W4.2d remote administration

Status: implemented; developer and native verification pending. Requires a bootstrapped Linux RIPUH host. W4.1 server packages remain compatible; reinstall only `ripuhdev` for this increment.

```sh
ripuhdev my-server doctor
ripuhdev my-server service list
ripuhdev my-server my-api status
ripuhdev my-server my-api start
ripuhdev my-server my-api stop
ripuhdev my-server my-api restart
ripuhdev my-server my-api logs -n 50 --since '10 minutes ago'
ripuhdev my-server my-api logs --follow
ripuhdev my-server my-api config show
ripuhdev my-server my-api validate
```

Host and application scopes accept contextual `--help`. These requests use the existing stored administrator references or explicit admin flags. An explicit SSH alias does not inherit stored references. A profile without a platform cache, or one with an alias/port override, is probed without overwriting the saved profile. Windows remote administration is not yet supported: its SSH integration is planned for W6. The native Windows server CLI is unaffected.

## Execution and authentication

The transport maps a closed set of typed requests to `/usr/local/bin/ripuh`. Typed requests do not expose arbitrary command execution. W4.2h adds a separate interactive administrator login shortcut (`ripuhdev <server> ssh`); see [Native CLI and SSH sessions](native-cli.md). Every dynamic remote argument is POSIX-shell quoted. Names reserved by the server CLI are rejected for typed application operations. Explicit admin identity paths are passed as local OpenSSH arguments, not remote command arguments. SSH forwards neither the agent nor ports and does not reuse multiplexed sessions. Host-key checking is explicit (`ask` for a new key, rejection of changed keys). A restricted deployment username or private key under the local RIPUH deployment-key directory cannot be used for the new administrative transport. SSH aliases can select locally configured connections, but cannot confer privileges on a restricted server account.

Read-only requests such as config show use SSH without a PTY, preserving raw stdout. Doctor, start/stop/restart and logs use the administrative user's sudo access so diagnostics and journal reads are not silently limited by group membership. The command first verifies sudo access, then runs the fixed server CLI through sudo. With stdin and stdout attached to a terminal, elevation requests allocate a PTY and sudo can prompt. Otherwise elevation uses `sudo -n` and fails if authentication is required. SSH key passphrases are still handled by OpenSSH; use an agent if needed. Repeated connections may prompt again. Under interactive log follow, Ctrl-C terminates the remote command via the terminal; the normal SSH disconnect escape also remains available. With a pipe or redirected output, Ctrl-C terminates the local session; no detached RIPUH management process is started. Native cancellation behaviour must still be tested on a live host.

The streaming path inherits stdout, echoes stderr incrementally and retains only a bounded stderr tail for classification. Read-only capture is available internally for the next milestone; it does not permit streaming logs or privileged mutations. A remote exit status is returned by `ripuhdev` as its own exit status. The existing server CLI usually reports errors as 1. SSH reserves 255 for transport failures; diagnostic text distinguishes authentication, host-key rejection and other connection failures. A failed sudo preflight exits 77. A later sudo failure or native CLI failure is reported with its actual code and native diagnostic. Interrupted child processes without a numeric code are reported as 130. There is no fallback to another key/username or retry after a classified SSH failure.

## Configuration transfer primitive (not a public command yet)

W4.2e can reuse `RipuhDev::register_from_config`: read an operator-selected regular TOML file (up to 1 MiB) into a bounded local snapshot, create a fresh remote `/tmp/ripuh-admin.<uuid>` directory with mode 0700, send the bytes on non-PTY SSH stdin under umask 077 with noclobber, and verify the SHA-256 before invoking `ripuh add <app> --from <temporary-path>`. No temporary local copy is created; the input path and bytes are not interpolated into the remote shell. Native RIPUH still validates and provisions the application. This building block has no CLI entrypoint; the next milestone must supply preflight, confirmation, transactional provisioning and config editing. It does not itself guarantee rollback of failed server-side registration.

Cleanup removes only the generated file and newly created directory, without recursive deletion. Cleanup is attempted after a successful or failed transfer/registration, and warnings identify residual paths. A lost connection, SIGKILL, or abrupt termination can leave a private remote directory; inspect and remove it as the operator. The code does not claim server-side rollback or cleanup under all interruption conditions. If registration succeeds but cleanup fails, it reports that distinction.

W4.2e retires application HTTP probes. Upgrade the server package and workstation together; see `service-management.md`. Routine artifact uploads and the restricted SFTP security boundary are unchanged.
