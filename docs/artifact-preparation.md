# Transparent artifact preparation

`ripuhdev <server> <app> upload <path|->` consumes a gzip-compressed tar archive, without requiring any RIPUH-specific build files. The server still consumes the existing canonical protocol; it never trusts the workstation's validation.

```bash
ripuhdev my-server my-api upload ./my-api.tar.gz --version 1.0.0 --git-commit "$(git rev-parse HEAD)"
```

```bash
set -o pipefail
tar -C ./build-output -czf - . |
  ripuhdev my-server my-api upload - --version 1.0.1 --git-commit "$(git rev-parse HEAD)"
```

Options:

| Option | Default for ordinary archives |
| --- | --- |
| `--version` | UTC timestamp (`YYYYMMDDTHHMMSSZ`) and random UUID suffix |
| `--git-commit` | Omitted; hexadecimal hash, 7–64 characters |
| `--runtime` | Cached target runtime; otherwise required explicitly |
| `--configuration` | `Release`; informational build label only |
| `--identity` | Profile's default restricted deployment identity |

Accepted runtimes are `linux-x64`, `linux-arm64`, and `windows-x64`. Windows ingress remains unavailable until W6. A cached platform/runtime conflict is rejected, not silently overridden. The runtime declares the intended target; RIPUH does not inspect executable machine code. Old profiles need `--runtime linux-x64` (or the actual target) for plain archives; existing canonical manifests can supply the runtime instead. No admin credentials or remote detection are used. Git metadata is not a signature, and no Git repository is inspected implicitly.

A valid existing `artifact.json` is preserved byte-for-byte together with the entire archive. Explicit options must match its metadata; a canonical-looking filename must also match. A malformed or duplicate manifest is an error, never overwritten. A sibling `.sha256`, if present, must match the source snapshot (including the resolved source name when using an alias). The original file is not changed.

Ordinary input may use conventional `./` root-relative paths. The root directory marker is omitted; member contents, relative hierarchy and ordinary permission bits are retained. Files must have the configured entrypoint at the expected relative path. The upload preparation path requires portable UTF-8 names without backslashes/colons/control characters; maximum path length is 2048 bytes and depth 64. Absolute/traversal paths, duplicate entries, file/directory collisions, links and special file types are rejected. The prepared canonical archive is inspected again with Windows-specific restrictions when applicable. Owner/group, extended attributes, special permission bits and other archive metadata are not carried into generated artifacts; the server normalizes permissions independently.

Both source and canonical artifacts are bounded by 512 MiB compressed, 2 GiB member data, and 20,000 members; gzip decoding also has a bounded tar stream allowance for headers and padding. Stdin is spooled before validation; input and canonical output may temporarily occupy up to roughly 1 GiB together. Private local temporary directories hold snapshots and sidecars until the operation returns, including ordinary error paths. Forced termination may leave a private `upload-*` directory under the workstation configuration root; inspect and remove only abandoned directories. Use shell `pipefail` to see failures in producing a stream. A producer that emits a complete valid archive and subsequently fails cannot be detected by the receiving process.

For native uploads, `ripuh <app> upload` prepares and deploys synchronously without SSH; see [native CLI](native-cli.md). The workstation restricted SFTP transport sends the canonical archive, checksum, then `.ready` marker. It publishes no marker if either prior transfer fails. A failure during the final marker transfer has an inherently uncertain remote outcome. An unsuccessful transfer may leave incomplete payloads on the server; the updater still owns authoritative integrity checking and quarantine. Explicit release IDs are immutable once installed; reuse is rejected server-side. Upload success is not deployment success: inspect service status and logs. Use a new release ID for a changed build.
